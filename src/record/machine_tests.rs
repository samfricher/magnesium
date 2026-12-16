use std::collections::BTreeMap;

use chrono::{Duration, Local, NaiveTime, TimeZone};
use proptest::prelude::*;
use proptest_state_machine::{ReferenceStateMachine, StateMachineTest, prop_state_machine};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::state;
use super::store;
use super::tests::noon;
use super::turn::{self, Committed, ErrorKind, Row, TurnRequest};
use crate::study_day::{PASS_GAP_MS, Rollover, StudyDay};

const ITEMS: [&str; 4] = ["a", "b", "c", "d"];
const THREAD: &str = "claude:lesson";
const MINUTE: i64 = 60 * 1000;
const CLOCKS: [(u32, u32); 10] = [
    (23, 55),
    (0, 5),
    (1, 30),
    (3, 30),
    (3, 59),
    (4, 0),
    (4, 30),
    (7, 30),
    (12, 0),
    (22, 0),
];

#[derive(Clone, Debug)]
enum Step {
    Wait(i64),
    Until(u32, u32),
    Explain(usize),
    Pose(usize, &'static str),
    Answer {
        item: usize,
        mark: &'static str,
        help: &'static str,
        sure: Option<&'static str>,
        source: Option<&'static str>,
        slip: bool,
        posed: &'static str,
        step: Option<(usize, &'static str)>,
    },
    Notice(usize, &'static str),
    Strike(i64, bool),
    TestMark(usize, &'static str),
    Amend(&'static str, Option<usize>),
    Correct(usize, &'static str),
    Dispute(usize),
    End,
}

#[derive(Clone, Debug, Default)]
struct Told {
    now: i64,
    shown: BTreeMap<usize, i64>,
    shown_before: Option<i64>,
    kinds: Vec<(&'static str, bool)>,
    answers: Vec<usize>,
    turn_at: i64,
}

fn next_at(now: i64, hour: u32, minute: u32) -> i64 {
    let local = Local
        .timestamp_millis_opt(now)
        .single()
        .expect("a local time");
    let time = NaiveTime::from_hms_opt(hour, minute, 0).expect("a clock time");
    let mut day = local.date_naive();
    loop {
        if let Some(at) = Local.from_local_datetime(&day.and_time(time)).earliest()
            && at.timestamp_millis() > now
        {
            return at.timestamp_millis();
        }
        day += Duration::days(1);
    }
}

impl ReferenceStateMachine for Told {
    type State = Told;
    type Transition = Step;

    fn init_state() -> BoxedStrategy<Self::State> {
        Just(Told {
            now: noon(),
            ..Told::default()
        })
        .boxed()
    }

    fn transitions(state: &Self::State) -> BoxedStrategy<Self::Transition> {
        let item = 0..ITEMS.len();
        let mark = prop_oneof![
            4 => Just("right"),
            2 => Just("wrong"),
            1 => Just("partly"),
            1 => Just("blank")
        ];
        let answer = (
            item.clone(),
            mark.clone(),
            prop_oneof![5 => Just("none"), 1 => Just("hint"), 1 => Just("step")],
            proptest::option::of(prop_oneof![Just("sure"), Just("unsure"), Just("guess")]),
            proptest::option::weighted(
                0.4,
                prop_oneof![3 => Just("closed"), 1 => Just("open"), 1 => Just("peeked")],
            ),
            proptest::bool::weighted(0.3),
            prop_oneof![3 => Just("as_source"), 2 => Just("new_setting"), 1 => Just("step_supplied")],
            proptest::option::weighted(
                0.4,
                (item.clone(), prop_oneof![3 => Just("used"), 1 => Just("gap")]),
            ),
        )
            .prop_map(|(item, mark, help, sure, source, slip, posed, step)| Step::Answer {
                item,
                mark,
                help,
                sure,
                source,
                slip,
                posed,
                step,
            });
        let mut steps = vec![
            (
                3,
                prop_oneof![
                    Just(1_i64),
                    Just(5),
                    Just(59),
                    Just(359),
                    Just(360),
                    Just(361),
                    Just(1440)
                ]
                .prop_map(Step::Wait)
                .boxed(),
            ),
            (
                4,
                proptest::sample::select(CLOCKS.to_vec())
                    .prop_map(|(hour, minute)| Step::Until(hour, minute))
                    .boxed(),
            ),
            (2, item.clone().prop_map(Step::Explain).boxed()),
            (
                1,
                (
                    item.clone(),
                    prop_oneof![Just("as_source"), Just("new_setting")],
                )
                    .prop_map(|(item, posed)| Step::Pose(item, posed))
                    .boxed(),
            ),
            (9, answer.boxed()),
            (
                2,
                (item.clone(), prop_oneof![Just("used"), Just("gap")])
                    .prop_map(|(item, saw)| Step::Notice(item, saw))
                    .boxed(),
            ),
            (
                1,
                (1_i64..12, proptest::bool::ANY)
                    .prop_map(|(line, struck)| Step::Strike(line, struck))
                    .boxed(),
            ),
            (
                1,
                (item.clone(), mark.clone())
                    .prop_map(|(item, mark)| Step::TestMark(item, mark))
                    .boxed(),
            ),
            (1, Just(Step::End).boxed()),
        ];
        if !state.kinds.is_empty() {
            steps.push((
                2,
                (
                    prop_oneof![Just("explain"), Just("talk"), Just("question")],
                    proptest::option::of(item),
                )
                    .prop_map(|(message, item)| Step::Amend(message, item))
                    .boxed(),
            ));
        }
        if !state.answers.is_empty() {
            let count = state.answers.len();
            steps.push((
                2,
                (0..count, mark)
                    .prop_map(|(nth, mark)| Step::Correct(nth, mark))
                    .boxed(),
            ));
            steps.push((1, (0..count).prop_map(Step::Dispute).boxed()));
        }
        proptest::strategy::Union::new_weighted(steps).boxed()
    }

    fn preconditions(state: &Self::State, step: &Self::Transition) -> bool {
        match step {
            Step::Amend(_, _) => !state.kinds.is_empty(),
            Step::Correct(nth, _) | Step::Dispute(nth) => *nth < state.answers.len(),
            _ => true,
        }
    }

    fn apply(mut state: Self::State, step: &Self::Transition) -> Self::State {
        state.shown_before = None;
        match step {
            Step::Wait(minutes) => state.now += minutes * MINUTE,
            Step::Until(hour, minute) => state.now = next_at(state.now, *hour, *minute),
            Step::Explain(item) => {
                state.now += MINUTE;
                state.shown.insert(*item, state.now);
                state.kinds.push(("explain", false));
            }
            Step::Strike(_, _) => {
                state.now += MINUTE;
                return state;
            }
            Step::Pose(_, _)
            | Step::Notice(_, _)
            | Step::Correct(_, _)
            | Step::Dispute(_)
            | Step::End => {
                state.now += MINUTE;
                state.kinds.push(("talk", false));
            }
            Step::Answer { item, .. } => {
                state.now += MINUTE;
                state.shown_before = state.shown.get(item).copied();
                state.shown.insert(*item, state.now);
                state.kinds.push(("answer", true));
                state.answers.push(*item);
            }
            Step::TestMark(item, _) => {
                state.now += MINUTE;
                state.kinds.push(("answer", true));
                state.answers.push(*item);
            }
            Step::Amend(message, item) => {
                state.now += MINUTE;
                if let Some(item) = item {
                    let at = state
                        .shown
                        .get(item)
                        .map_or(state.turn_at, |shown| (*shown).max(state.turn_at));
                    state.shown.insert(*item, at);
                }
                if let Some(last) = state.kinds.last_mut() {
                    last.0 = message;
                }
                return state;
            }
        }
        if !matches!(step, Step::Wait(_) | Step::Until(_, _)) {
            state.turn_at = state.now;
        }
        state
    }
}

struct Record {
    conn: Connection,
    n: u32,
    answer_ids: Vec<String>,
    rows: [i64; 6],
}

const TABLES: [&str; 6] = [
    "turns",
    "answers",
    "answer_items",
    "amendments",
    "corrections",
    "disputes",
];

fn written(conn: &mut Connection, n: u32, request: &Value, amend: bool, at: i64) -> Committed {
    let parsed: TurnRequest = serde_json::from_value(request.clone()).expect("a turn request");
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    let row = if amend {
        Row::Unsent(
            turn::unsent_turn(conn, THREAD)
                .expect("the record reads")
                .expect("the latest turn has no reply sent"),
        )
    } else {
        Row::New {
            id: &id,
            target: Some("m".into()),
            learner_event: Some(&event),
            reported: false,
        }
    };
    let checked =
        turn::checked(&parsed).unwrap_or_else(|error| panic!("{request} was refused: {error}"));
    turn::write(conn, THREAD, &checked, row, turn::Said::default(), at)
        .unwrap_or_else(|error| panic!("{request} was refused: {error}"))
}

fn passes_of(conn: &Connection, item: &str, at: i64) -> (usize, bool) {
    state::states(conn, at)
        .get(item)
        .map_or((0, false), |state| (state.passes.len(), state.reset))
}

impl StateMachineTest for Record {
    type SystemUnderTest = Record;
    type Reference = Told;

    fn init_test(_: &Told) -> Self::SystemUnderTest {
        Rollover::default().make_current();
        Record {
            conn: store::in_memory().expect("a record in memory"),
            n: 0,
            answer_ids: Vec::new(),
            rows: [0; 6],
        }
    }

    fn apply(mut record: Self::SystemUnderTest, told: &Told, step: Step) -> Self::SystemUnderTest {
        let at = told.now;
        record.n += 1;
        let n = record.n;
        match step {
            Step::Wait(_) | Step::Until(_, _) => {}
            Step::Explain(item) => {
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": "explain", "reply": {"explained": [ITEMS[item]]}}),
                    false,
                    at,
                );
            }
            Step::Pose(item, posed) => {
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": "talk", "reply": {"explained": [], "task": {"ref": format!("k{n}"), "items": [ITEMS[item]], "posed": posed}}}),
                    false,
                    at,
                );
            }
            Step::Answer {
                item,
                mark,
                help,
                sure,
                source,
                slip,
                posed,
                step,
            } => {
                let id = ITEMS[item];
                let (before, _) = passes_of(&record.conn, id, at);
                let mut part = json!({"item": id, "mark": mark});
                if slip && mark != "right" {
                    part["error"] = json!("slip");
                }
                let mut answer = json!({"items": [part], "help": help, "posed": posed});
                if let Some(sure) = sure {
                    answer["confidence"] = json!(sure);
                }
                if let Some(source) = source {
                    answer["source"] = json!(source);
                }
                let committed = written(
                    &mut record.conn,
                    n,
                    &json!({"message": "answer", "answers": [answer], "noticed": step.iter().map(|(step, saw)| json!({"item": ITEMS[*step], "saw": saw, "words": "in the answer", "in_answer": "it"})).collect::<Vec<_>>()}),
                    false,
                    at,
                );
                let (_, _, outcome, error) = &committed.answers[0].marks[0];
                let (after, reset) = passes_of(&record.conn, id, at);
                match outcome.outcome {
                    "pass" => {
                        assert_eq!(mark, "right");
                        assert_eq!(help, "none");
                        assert_ne!(posed, "step_supplied");
                        assert_eq!(source, Some("closed"));
                        if let Some(shown) = told.shown_before {
                            assert!(
                                at - shown >= PASS_GAP_MS,
                                "a pass {} minutes after the item was last shown or asked",
                                (at - shown) / MINUTE
                            );
                            assert!(
                                StudyDay::of(at, Rollover::default())
                                    > StudyDay::of(shown, Rollover::default()),
                                "a pass on the study day the item was last shown or asked"
                            );
                        }
                        assert!(after == before + 1 || after == before);
                    }
                    "missed" if *error == Some(ErrorKind::Slip) => assert_eq!(after, before),
                    "missed" | "helped" => {
                        assert_eq!(after, 0);
                        assert!(reset);
                    }
                    "practised" => assert_eq!(after, before),
                    other => panic!("a practice answer was recorded as {other}"),
                }
                record.answer_ids.push(committed.answers[0].id.clone());
            }
            Step::Notice(item, saw) => {
                let before = passes_of(&record.conn, ITEMS[item], at);
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": "talk", "noticed": [{"item": ITEMS[item], "saw": saw, "words": "in talk"}]}),
                    false,
                    at,
                );
                assert_eq!(passes_of(&record.conn, ITEMS[item], at), before);
            }
            Step::Strike(line, struck) => {
                let there: bool = record
                    .conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM observations WHERE observation_no = ?1)",
                        [line],
                        |r| r.get(0),
                    )
                    .expect("a count");
                let done = super::noticed::strike(&mut record.conn, line, struck, at);
                assert_eq!(done.is_ok(), there);
            }
            Step::TestMark(item, mark) => {
                let committed = written(
                    &mut record.conn,
                    n,
                    &json!({"message": "talk", "answers": [{"items": [{"item": ITEMS[item], "mark": mark}], "help": "none", "kind": "test", "test": "Quiz", "sat_on": crate::sittings::local_day(at).to_string()}]}),
                    false,
                    at,
                );
                assert_eq!(committed.answers[0].marks[0].2.outcome, "test");
                record.answer_ids.push(committed.answers[0].id.clone());
            }
            Step::Amend(message, item) => {
                let explained: Vec<&str> = item.into_iter().map(|item| ITEMS[item]).collect();
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": message, "reply": {"explained": explained}}),
                    true,
                    at,
                );
            }
            Step::Correct(nth, mark) => {
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": "talk", "correct": [{"answer": record.answer_ids[nth], "item": ITEMS[told.answers[nth]], "mark": mark, "note": "marked again"}]}),
                    false,
                    at,
                );
            }
            Step::Dispute(nth) => {
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": "talk", "dispute": [{"item": ITEMS[told.answers[nth]], "answer": record.answer_ids[nth]}]}),
                    false,
                    at,
                );
            }
            Step::End => {
                written(
                    &mut record.conn,
                    n,
                    &json!({"message": "talk", "end_sitting": true}),
                    false,
                    at,
                );
            }
        }
        for (place, table) in TABLES.iter().enumerate() {
            let rows: i64 = record
                .conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .expect("a count");
            assert!(rows >= record.rows[place], "{table} lost a row");
            record.rows[place] = rows;
        }
        record
    }

    fn check_invariants(record: &Self::SystemUnderTest, told: &Told) {
        let conn = &record.conn;
        assert!(state::projections_current(conn));
        let kept = state::projection_text(conn).expect("the projections read");
        conn.execute_batch("SAVEPOINT rebuilt")
            .expect("a savepoint");
        state::rebuild_in(conn).expect("the projections rebuild");
        let rebuilt = state::projection_text(conn).expect("the projections read");
        conn.execute_batch("ROLLBACK TO rebuilt; RELEASE rebuilt")
            .expect("the rebuild is undone");
        assert_eq!(kept, rebuilt, "the kept projections differ from a rebuild");
        let model = state::Model::load(conn);
        let replayed: BTreeMap<String, state::ItemState> = state::events(conn, i64::MAX)
            .into_iter()
            .map(|(item, list)| (item, state::fold(&list, &model)))
            .collect();
        assert_eq!(
            state::projected(conn).expect("the projections read"),
            replayed
        );
        let explains: i64 = conn
            .query_row(
                "SELECT count(*) FROM turn_kinds WHERE message = 'explain'",
                [],
                |r| r.get(0),
            )
            .expect("a count");
        let expected = told
            .kinds
            .iter()
            .filter(|(message, answered)| !answered && *message == "explain")
            .count();
        assert_eq!(explains as usize, expected, "{:?}", told.kinds);
        let schedule = super::schedule::compute(conn, None, told.now, told.now);
        for (item, plan) in &schedule.items {
            let Some(state) = replayed.get(item).filter(|state| state.last.is_some()) else {
                assert!(plan.gap.is_some() && !plan.settled);
                continue;
            };
            let needed = if state.reset { 3 } else { 2 };
            assert_eq!(plan.needed, needed);
            assert_eq!(
                plan.settled,
                plan.passes.len() >= needed && plan.passes.iter().any(|(_, new)| *new)
            );
            let mut days: Vec<_> = plan.passes.iter().map(|(day, _)| *day).collect();
            days.dedup();
            assert_eq!(days.len(), plan.passes.len());
            assert!(days.is_sorted());
            if let Some(memory) = &state.memory {
                assert!(memory.stability.is_finite() && memory.stability > 0.0);
            }
        }
    }
}

prop_state_machine! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_record_built_from_any_sequence_of_turns_keeps_its_rules(sequential 1..40 => Record);
}
