use std::collections::BTreeSet;

use proptest::prelude::*;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::super::tests::{DAY, MINUTE, noon};
use super::super::turn::{self, Committed, Row, TurnRequest};
use super::super::{adapt, evidence, facts, noticed, schedule, state, store};
use super::{leave_out, news, strike};

const THREADS: [&str; 2] = ["claude:one", "claude:two"];
const ITEMS: [&str; 4] = ["a", "b", "c", "d"];
const REFS: [&str; 3] = ["d1", "d2", "d3"];

fn send(
    conn: &mut Connection,
    thread: &str,
    n: usize,
    request: Value,
    own_ids: bool,
    at: i64,
) -> Result<Committed, String> {
    send_late(conn, thread, n, request, own_ids, at, None)
}

fn send_late(
    conn: &mut Connection,
    thread: &str,
    n: usize,
    request: Value,
    own_ids: bool,
    at: i64,
    sent_ms: Option<i64>,
) -> Result<Committed, String> {
    let request: TurnRequest = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    let row = Row::New {
        id: &id,
        target: Some("m".into()),
        learner_event: Some(&event),
        reported: false,
    };
    let said = turn::Said {
        own_ids,
        sent_ms,
        ..Default::default()
    };
    turn::write(conn, thread, &turn::checked(&request)?, row, said, at)
}

fn add(
    conn: &mut Connection,
    thread: &str,
    request: Value,
    own_ids: bool,
    at: i64,
    sent_ms: Option<i64>,
) -> Committed {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let unsent = turn::unsent_turn(conn, thread).unwrap().unwrap();
    let said = turn::Said {
        own_ids,
        sent_ms,
        ..Default::default()
    };
    turn::write(
        conn,
        thread,
        &turn::checked(&request).unwrap(),
        Row::Unsent(unsent),
        said,
        at,
    )
    .unwrap()
}

fn pose(reference: &str, items: &[&str], explained: &[&str]) -> Value {
    json!({"message": "talk", "reply": {"explained": explained, "task": {"ref": reference, "items": items, "posed": "as_source"}}})
}

fn answer(item: &str, mark: &str) -> Value {
    json!({"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed", "posed": "as_source"})
}

fn with(request: Value, answers: Value) -> Value {
    let mut request = request;
    request["message"] = json!("answer");
    request["answers"] = answers;
    request
}

fn text_of(conn: &Connection, sql: &str) -> Vec<String> {
    let mut statement = conn.prepare(sql).unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |r| {
            (0..columns)
                .map(|at| {
                    r.get::<_, rusqlite::types::Value>(at)
                        .map(|v| format!("{v:?}"))
                })
                .collect::<rusqlite::Result<Vec<_>>>()
                .map(|cells| cells.join(" "))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn derived(conn: &Connection, now: i64) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut say = |name: &str, text: String| out.push((name.to_owned(), text));
    say(
        "marks",
        text_of(
            conn,
            "SELECT t.turn_no, a.at_ms, a.ref, a.posed, k.ref, k.turn_no, m.item, m.mark, m.outcome, m.why, m.error, m.source
               FROM marks m JOIN answers a ON a.answer_no = m.answer_no JOIN turns t ON t.turn_no = a.turn_no
               LEFT JOIN tasks k ON k.task_no = a.task_no ORDER BY a.answer_no, m.item",
        )
        .join("\n"),
    );
    say(
        "tasks",
        text_of(
            conn,
            "SELECT k.turn_no, k.thread, k.ref, k.posed, k.closed_turn,
                    (SELECT group_concat(item) FROM (SELECT item FROM task_items i WHERE i.task_no = k.task_no ORDER BY item))
               FROM tasks k ORDER BY k.task_no",
        )
        .join("\n"),
    );
    say(
        "the schedule",
        schedule::to_json(conn, None, None, now).to_string(),
    );
    say("the errors", evidence::errors(conn, None).to_string());
    say(
        "the plan's evidence",
        format!("{:?}", adapt::read(conn, None)),
    );
    say("the pace", format!("{:?}", schedule::pace(conn, now)));
    let moves = state::Moves::load(conn);
    let lines = noticed::rows(conn, &moves, now);
    let unnumbered: Vec<_> = lines
        .iter()
        .map(|(item, rows)| {
            let rows: Vec<_> = rows
                .iter()
                .map(|row| noticed::Row {
                    no: 0,
                    ..row.clone()
                })
                .collect();
            (item, rows)
        })
        .collect();
    say("what was noticed", format!("{unnumbered:?}"));
    say(
        "each item's state, open gaps and steps with it",
        format!("{:?}", state::states(conn, now)),
    );
    say(
        "what followed each explanation",
        format!("{:?}", noticed::forms(conn, &moves, &lines, now)),
    );
    for thread in THREADS {
        say(
            "the open task",
            format!("{:?}", facts::open_task(conn, thread)),
        );
    }
    say(
        "the state the tutor reads",
        facts::state_lines(conn, None, None, None, now, Some(false)).join("\n"),
    );
    for item in ITEMS {
        say("an item's line", facts::phrase(conn, item, now));
    }
    out
}

fn same(left: &Connection, right: &Connection, now: i64) -> Result<(), String> {
    for ((name, left), (_, right)) in derived(left, now).into_iter().zip(derived(right, now)) {
        if left != right {
            return Err(format!(
                "{name} differs\n--- one\n{left}\n--- other\n{right}"
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct Said {
    thread: usize,
    wait: i64,
    answers: Vec<Given>,
    task: Option<(usize, BTreeSet<usize>, &'static str)>,
    explained: BTreeSet<usize>,
    correct: Option<Fixed>,
    noticed: Option<(usize, &'static str, bool)>,
    calls: Calls,
    sent_before: Option<i64>,
}

#[derive(Clone, Copy, Debug)]
enum Calls {
    One,
    ReplyLater,
    AnswersLater,
}

#[derive(Clone, Debug)]
struct Fixed {
    nth: usize,
    mark: &'static str,
    error: Option<&'static str>,
    source: Option<&'static str>,
}

#[derive(Clone, Debug)]
struct Given {
    item: usize,
    also: Option<usize>,
    mark: &'static str,
    help: &'static str,
    source: &'static str,
    slip: bool,
    posed: &'static str,
    sure: Option<&'static str>,
    test: bool,
    strike: Option<usize>,
}

fn given() -> impl Strategy<Value = Given> {
    (
        (
            0..ITEMS.len(),
            proptest::option::weighted(0.2, 0..ITEMS.len()),
            prop_oneof![5 => Just("right"), 3 => Just("wrong"), 1 => Just("partly")],
            prop_oneof![6 => Just("none"), 1 => Just("hint")],
            prop_oneof![6 => Just("closed"), 1 => Just("open")],
        ),
        (
            proptest::bool::weighted(0.5),
            prop_oneof![3 => Just("as_source"), 1 => Just("new_setting")],
            proptest::option::of(prop_oneof![Just("sure"), Just("guess")]),
            proptest::bool::weighted(0.05),
            proptest::option::weighted(0.35, 0..6_usize),
        ),
    )
        .prop_map(
            |((item, also, mark, help, source), (slip, posed, sure, test, strike))| Given {
                item,
                also: also.filter(|also| *also != item),
                mark,
                help,
                source,
                slip,
                posed,
                sure,
                test,
                strike,
            },
        )
}

fn said() -> impl Strategy<Value = Said> {
    (
        prop_oneof![4 => Just(0_usize), 1 => Just(1)],
        prop_oneof![
            4 => Just(2 * MINUTE),
            2 => Just(50 * MINUTE),
            2 => Just(7 * 60 * MINUTE),
            2 => Just(DAY)
        ],
        proptest::collection::vec(given(), 0..3),
        proptest::option::weighted(
            0.5,
            (
                0..REFS.len(),
                proptest::collection::btree_set(0..ITEMS.len(), 1..3),
                prop_oneof![4 => Just("as_source"), 1 => Just("new_setting")],
            ),
        ),
        proptest::collection::btree_set(0..ITEMS.len(), 0..2),
        proptest::option::weighted(
            0.25,
            (
                0..20_usize,
                prop_oneof![Just("right"), Just("wrong")],
                proptest::option::of(prop_oneof![Just("slip"), Just("gap")]),
                proptest::option::weighted(0.3, prop_oneof![Just("open"), Just("closed")]),
            )
                .prop_map(|(nth, mark, error, source)| Fixed {
                    nth,
                    mark,
                    error: error.filter(|_| mark == "wrong"),
                    source,
                }),
        ),
        proptest::option::weighted(0.4, (0..ITEMS.len(), prop_oneof![Just("gap"), Just("used")], any::<bool>())),
        prop_oneof![5 => Just(Calls::One), 2 => Just(Calls::ReplyLater), 2 => Just(Calls::AnswersLater)],
        proptest::option::weighted(0.3, 1..8_i64),
    )
        .prop_map(
            |(thread, wait, answers, task, explained, correct, noticed, calls, eighths)| Said {
                thread,
                wait,
                answers,
                task,
                explained,
                correct,
                noticed,
                calls,
                sent_before: eighths.map(|eighths| wait * eighths / 8),
            },
        )
}

fn names(list: &BTreeSet<usize>) -> Vec<&'static str> {
    list.iter().map(|at| ITEMS[*at]).collect()
}

fn part(item: usize, given: &Given) -> Value {
    let error = (given.mark != "right" && given.help == "none").then_some(if given.slip {
        "slip"
    } else {
        "gap"
    });
    json!({"item": ITEMS[item], "mark": given.mark, "error": error})
}

fn record_of(given: &Given, reference: Option<String>) -> Value {
    let items: Vec<Value> = std::iter::once(given.item)
        .chain(given.also)
        .map(|item| part(item, given))
        .collect();
    let mut out =
        json!({"items": items, "help": given.help, "posed": given.posed, "ref": reference});
    if given.test {
        out["kind"] = json!("test");
        out["test"] = json!("midterm");
        out["sat_on"] = json!(crate::sittings::local_day(noon()).to_string());
    } else {
        out["source"] = json!(given.source);
        out["confidence"] = json!(given.sure);
    }
    out
}

struct Run {
    conn: Connection,
    ids: Vec<Option<String>>,
}

impl Run {
    fn new() -> Self {
        Self {
            conn: store::in_memory().unwrap(),
            ids: Vec::new(),
        }
    }

    fn turn(
        &mut self,
        n: usize,
        said: &Said,
        own_ids: bool,
        at: i64,
        without: bool,
        struck: &[bool],
    ) {
        let several = said.answers.len() > 1;
        let first = self.ids.len();
        let keep = |nth: usize| !(without && said.answers[nth].strike.is_some());
        let answers: Vec<Value> = said
            .answers
            .iter()
            .enumerate()
            .filter(|(nth, _)| keep(*nth))
            .map(|(nth, given)| {
                record_of(
                    given,
                    several.then(|| format!("{}.{nth}", REFS[nth % REFS.len()])),
                )
            })
            .collect();
        let mut request =
            json!({"message": "talk", "reply": {"explained": names(&said.explained)}});
        if let Some((reference, items, posed)) = &said.task {
            request["reply"]["task"] =
                json!({"ref": REFS[*reference], "items": names(items), "posed": posed});
        }
        if !answers.is_empty() {
            request = with(request, json!(answers));
        }
        if let Some(fix) = &said.correct
            && fix.nth < first
            && !struck[fix.nth]
            && let Some(id) = &self.ids[fix.nth]
        {
            let (id, item) = id.split_once(' ').unwrap();
            request["correct"] = json!([{"answer": id, "item": item, "mark": fix.mark,
                "error": fix.error, "source": fix.source}]);
        }
        let mut named = Vec::new();
        if let Some((item, saw, in_answer)) = said.noticed {
            if in_answer && !said.answers.is_empty() {
                for nth in (0..said.answers.len()).filter(|nth| keep(*nth)) {
                    let reference = if several {
                        format!("{}.{nth}", REFS[nth % REFS.len()])
                    } else {
                        "it".to_owned()
                    };
                    named.push(
                        json!({"item": ITEMS[(item + nth) % ITEMS.len()], "saw": saw,
                        "words": "seen in it", "in_answer": reference}),
                    );
                }
            } else {
                request["noticed"] =
                    json!([{"item": ITEMS[item], "saw": saw, "words": "said beside it"}]);
            }
        }
        let thread = THREADS[said.thread];
        let sent = said.sent_before.map(|before| at - before);
        let later = |request: &mut Value, parts: &[&str]| -> Value {
            let whole = request.as_object_mut().unwrap();
            let taken = parts
                .iter()
                .filter_map(|part| whole.remove_entry(*part))
                .collect();
            Value::Object(taken)
        };
        if !named.is_empty() && !matches!(said.calls, Calls::AnswersLater) {
            let mut lines = request["noticed"].as_array().cloned().unwrap_or_default();
            lines.extend(named.iter().cloned());
            request["noticed"] = json!(lines);
        }
        let committed = match said.calls {
            Calls::ReplyLater => {
                let reply = later(&mut request, &["reply"]);
                let committed =
                    send_late(&mut self.conn, thread, n, request, own_ids, at, sent).unwrap();
                add(&mut self.conn, thread, reply, own_ids, at + 1000, sent);
                committed
            }
            Calls::AnswersLater if request["answers"].is_array() => {
                let mut answers = later(&mut request, &["answers", "reply"]);
                if !named.is_empty() {
                    answers["noticed"] = json!(named);
                }
                request["message"] = json!("talk");
                send_late(&mut self.conn, thread, n, request, own_ids, at, sent).unwrap();
                add(&mut self.conn, thread, answers, own_ids, at + 1000, sent)
            }
            _ => send_late(&mut self.conn, thread, n, request, own_ids, at, sent).unwrap(),
        };
        let mut made = committed.answers.iter();
        for nth in 0..said.answers.len() {
            let id = keep(nth)
                .then(|| made.next().unwrap())
                .map(|made| format!("{} {}", made.id, made.marks[0].item));
            self.ids.push(id);
        }
    }

    fn strike(&mut self, nth: usize, struck: bool, at: i64) {
        let id = self.ids[nth].clone().unwrap();
        let (id, _) = id.split_once(' ').unwrap();
        assert!(strike(&mut self.conn, id, struck, at).unwrap());
    }
}

fn struck_in(history: &[Said]) -> Vec<bool> {
    history
        .iter()
        .flat_map(|said| said.answers.iter().map(|given| given.strike.is_some()))
        .collect()
}

#[test]
fn one_of_two_answers_struck_takes_its_own_noticed_line_and_leaves_the_other_answers_line_and_note()
{
    let given = |item: usize, struck: bool| Given {
        item,
        also: None,
        mark: "right",
        help: "none",
        source: "closed",
        slip: false,
        posed: "as_source",
        sure: None,
        test: false,
        strike: struck.then_some(0),
    };
    let quiet = Said {
        thread: 0,
        wait: 2 * MINUTE,
        answers: Vec::new(),
        task: None,
        explained: BTreeSet::new(),
        correct: None,
        noticed: None,
        calls: Calls::One,
        sent_before: None,
    };
    for saw in ["used", "gap"] {
        for first_struck in [true, false] {
            for item in 0..ITEMS.len() {
                let history = [
                    Said {
                        answers: vec![given(0, first_struck), given(3, !first_struck)],
                        noticed: Some((item, saw, true)),
                        ..quiet.clone()
                    },
                    quiet.clone(),
                ];
                let struck = struck_in(&history);
                let (mut whole, mut never) = (Run::new(), Run::new());
                let mut at = noon();
                for (n, said) in history.iter().enumerate() {
                    at += said.wait;
                    whole.turn(n, said, false, at, false, &struck);
                    never.turn(n, said, false, at, true, &struck);
                }
                let now = at + 5 * MINUTE;
                let before = derived(&whole.conn, now);
                let nth = struck.iter().position(|struck| *struck).unwrap();
                whole.strike(nth, true, now);
                assert_eq!(
                    same(&whole.conn, &never.conn, now),
                    Ok(()),
                    "{saw}, first struck {first_struck}, item {item}"
                );
                whole.strike(nth, false, now);
                assert_eq!(derived(&whole.conn, now), before);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_struck_answer_leaves_every_number_as_if_it_had_never_been_recorded(
        history in proptest::collection::vec(said(), 2..12),
        mapped in proptest::option::of(0..8_usize),
    ) {
        let struck = struck_in(&history);
        let (mut whole, mut never) = (Run::new(), Run::new());
        let mut at = noon();
        for (n, said) in history.iter().enumerate() {
            at += said.wait;
            whole.turn(n, said, mapped.is_none_or(|from| n < from), at, false, &struck);
            never.turn(n, said, mapped.is_none_or(|from| n < from), at, true, &struck);
        }
        let now = at + 5 * MINUTE;
        let before = derived(&whole.conn, now);
        for nth in (0..struck.len()).filter(|nth| struck[*nth]) {
            whole.strike(nth, true, now);
        }
        prop_assert_eq!(same(&whole.conn, &never.conn, now), Ok(()));
        leave_out(&whole.conn).unwrap();
        prop_assert_eq!(same(&whole.conn, &never.conn, now), Ok(()));
        for nth in (0..struck.len()).filter(|nth| struck[*nth]) {
            whole.strike(nth, false, now);
        }
        prop_assert_eq!(derived(&whole.conn, now), before);
    }

    #[test]
    fn a_lesson_that_goes_on_after_a_strike_records_what_it_would_have_without_the_answer(
        history in proptest::collection::vec(said(), 2..12),
        mapped in proptest::option::of(0..8_usize),
    ) {
        let struck = struck_in(&history);
        let (mut whole, mut never) = (Run::new(), Run::new());
        let mut at = noon();
        let mut waiting: Vec<(usize, usize)> = Vec::new();
        for (n, said) in history.iter().enumerate() {
            at += said.wait;
            let first = whole.ids.len();
            whole.turn(n, said, mapped.is_none_or(|from| n < from), at, false, &struck);
            never.turn(n, said, mapped.is_none_or(|from| n < from), at, true, &struck);
            waiting.extend(
                said.answers
                    .iter()
                    .enumerate()
                    .filter_map(|(nth, given)| Some((n + given.strike?, first + nth))),
            );
            for (_, nth) in waiting.extract_if(.., |(when, _)| *when <= n) {
                whole.strike(nth, true, at + MINUTE);
            }
        }
        for (_, nth) in waiting {
            whole.strike(nth, true, at + MINUTE);
        }
        let now = at + 5 * MINUTE;
        prop_assert_eq!(same(&whole.conn, &never.conn, now), Ok(()));
    }
}

#[test]
fn an_answer_struck_beside_another_leaves_what_the_other_showed() {
    let new_setting = |item: &str| {
        let mut request = pose("d1", &[item], &[]);
        request["reply"]["task"]["posed"] = json!("new_setting");
        request
    };
    let history = |struck: bool| {
        let mut conn = store::in_memory().unwrap();
        let mut at = noon();
        let mut say = |conn: &mut Connection, n, request| {
            at += 2 * MINUTE;
            send(conn, THREADS[0], n, request, false, at).unwrap()
        };
        say(&mut conn, 1, new_setting("c"));
        let mut answers = json!([
            {"ref": "d1", "items": [{"item": "c", "mark": "right"}], "help": "none", "source": "closed"},
            {"ref": "own", "items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"},
        ]);
        if !struck {
            answers.as_array_mut().unwrap().pop();
        }
        let request = json!({"message": "answer", "answers": answers, "noticed": [
            {"item": "b", "saw": "used", "words": "used it to finish", "in_answer": "d1"}]});
        let answered = say(&mut conn, 2, request);
        say(&mut conn, 3, new_setting("b"));
        if struck {
            strike(&mut conn, &answered.answers[1].id, true, noon() + DAY).unwrap();
        }
        state::states(&conn, noon() + DAY)
    };
    let kept = history(true);
    assert_eq!(kept["b"].passes.len(), 1);
    assert_eq!(kept, history(false));
}

#[test]
fn the_task_a_struck_answer_closed_is_open_again_and_its_next_answer_can_pass() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    send(&mut conn, lesson, 1, pose("d1", &["a"], &[]), false, noon()).unwrap();
    let question = send(
        &mut conn,
        lesson,
        2,
        with(pose("d1", &["a"], &[]), json!([answer("a", "wrong")])),
        false,
        noon() + MINUTE,
    )
    .unwrap();
    strike(
        &mut conn,
        &question.answers[0].id,
        true,
        noon() + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(
        facts::open_task(&conn, lesson).as_deref(),
        Some("d1 (a), posed as the source poses it")
    );
    let real = send(
        &mut conn,
        lesson,
        3,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed"}]}),
        false,
        noon() + 3 * MINUTE,
    )
    .unwrap();
    assert_eq!(real.answers[0].marks[0].verdict.outcome, "pass");
    assert_eq!(real.answers[0].question.as_deref(), Some("d1"));
    assert_eq!(facts::open_task(&conn, lesson), None);
}

#[test]
fn an_answer_given_after_the_one_struck_is_judged_again_against_the_task_itself() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    send(&mut conn, lesson, 1, pose("d1", &["a"], &[]), false, noon()).unwrap();
    let question = send(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [answer("a", "wrong")]}),
        false,
        noon() + MINUTE,
    )
    .unwrap();
    let real = send(
        &mut conn,
        lesson,
        3,
        json!({"message": "answer", "answers": [answer("a", "right")]}),
        false,
        noon() + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(real.answers[0].marks[0].verdict.outcome, "practised");
    let outcome = |conn: &Connection| -> Vec<String> {
        text_of(
            conn,
            "SELECT m.mark, m.outcome, a.ref FROM marks m JOIN answers a ON a.answer_no = m.answer_no ORDER BY a.answer_no",
        )
    };
    let before = outcome(&conn);
    let id = &question.answers[0].id;
    strike(&mut conn, id, true, noon() + 3 * MINUTE).unwrap();
    assert_eq!(outcome(&conn), [r#"Text("right") Text("pass") Text("d1")"#]);
    strike(&mut conn, id, false, noon() + 4 * MINUTE).unwrap();
    assert_eq!(outcome(&conn), before);
}

#[test]
fn an_answer_marked_the_day_after_it_was_sent_is_judged_again_by_when_it_was_sent() {
    const HOUR: i64 = 60 * MINUTE;
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    let three = noon() + 15 * HOUR;
    let explained = json!({"message": "talk", "reply": {"explained": ["a"]}});
    send(&mut conn, lesson, 1, explained, false, three).unwrap();
    let question = send(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [answer("a", "wrong")]}),
        false,
        three + 2 * HOUR,
    )
    .unwrap();
    let late = send_late(
        &mut conn,
        lesson,
        3,
        json!({"message": "answer", "answers": [answer("a", "right")]}),
        false,
        three + DAY + 9 * HOUR,
        Some(three + 2 * HOUR + 30 * MINUTE),
    )
    .unwrap();
    assert_eq!(late.answers[0].marks[0].verdict.outcome, "practised");
    let id = &question.answers[0].id;
    strike(&mut conn, id, true, three + DAY + 10 * HOUR).unwrap();
    assert_eq!(
        text_of(&conn, "SELECT m.mark, m.outcome, m.why FROM marks m"),
        [
            r#"Text("right") Text("practised") Text("shown or asked at 03:00, under 6 hours before: a pass needs a night's sleep and 6 hours between")"#
        ]
    );
}

#[test]
fn an_answer_marked_while_another_was_struck_is_judged_again_when_that_one_is_put_back() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    send(&mut conn, lesson, 1, pose("d1", &["a"], &[]), false, noon()).unwrap();
    let first = send(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [answer("a", "wrong")]}),
        false,
        noon() + MINUTE,
    )
    .unwrap();
    send(
        &mut conn,
        lesson,
        3,
        json!({"message": "talk"}),
        false,
        noon() + 2 * MINUTE,
    )
    .unwrap();
    let id = &first.answers[0].id;
    strike(&mut conn, id, true, noon() + 3 * MINUTE).unwrap();
    let second = add(
        &mut conn,
        lesson,
        json!({"answers": [answer("a", "right")]}),
        false,
        noon() + 4 * MINUTE,
        None,
    );
    assert_eq!(second.answers[0].marks[0].verdict.outcome, "pass");
    let outcome = |conn: &Connection| {
        text_of(
            conn,
            "SELECT m.mark, m.outcome FROM marks m ORDER BY m.answer_no",
        )
    };
    strike(&mut conn, id, false, noon() + 5 * MINUTE).unwrap();
    assert_eq!(
        outcome(&conn),
        [
            r#"Text("wrong") Text("missed")"#,
            r#"Text("right") Text("practised")"#
        ]
    );
}

#[test]
fn what_was_noticed_in_a_struck_answer_goes_with_it_and_comes_back_with_it() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    let explained = json!({"message": "talk", "reply": {"explained": [{"item": "b", "form": "two boxes side by side"}]},
        "noticed": [{"item": "c", "saw": "gap", "words": "said on its own"}]});
    send(&mut conn, lesson, 1, explained, false, noon()).unwrap();
    let carried = json!({"message": "answer", "answers": [answer("a", "right")],
        "noticed": [{"item": "b", "saw": "used", "words": "used it as a step", "in_answer": "it"},
                    {"item": "d", "saw": "gap", "words": "divided by n", "in_answer": "it"}]});
    let question = send(&mut conn, lesson, 2, carried, false, noon() + DAY).unwrap();
    let later = noon() + DAY + MINUTE;
    let view = |conn: &Connection| {
        let moves = state::Moves::load(conn);
        let rows = noticed::rows(conn, &moves, later);
        let forms = noticed::forms(conn, &moves, &rows, later);
        (
            rows.keys().cloned().collect::<Vec<_>>(),
            state::states(conn, later)
                .into_iter()
                .filter(|(_, state)| state.shown_gap.is_some())
                .map(|(item, _)| item)
                .collect::<Vec<_>>(),
            format!("{:?}", forms["b"][0].after),
            text_of(
                conn,
                "SELECT item || ' ' || saw FROM noticed ORDER BY item, saw",
            ),
        )
    };
    let before = view(&conn);
    assert_eq!(before.0, ["b", "c", "d"]);
    assert_eq!(before.1, ["c", "d"]);
    assert_eq!(before.2, "Right");
    assert_eq!(
        before.3,
        [
            r#"Text("b explained")"#,
            r#"Text("b used")"#,
            r#"Text("c gap")"#,
            r#"Text("d gap")"#
        ]
    );
    let id = &question.answers[0].id;
    strike(&mut conn, id, true, later).unwrap();
    let struck = view(&conn);
    assert_eq!(struck.0, ["c"]);
    assert_eq!(struck.1, ["c"]);
    assert_eq!(struck.2, "Nothing");
    assert_eq!(
        struck.3,
        [r#"Text("b explained")"#, r#"Text("c gap")"#],
        "what the tutor looks up leaves them out too"
    );
    strike(&mut conn, id, false, later).unwrap();
    assert_eq!(view(&conn), before);
}

#[test]
fn a_task_the_lesson_has_moved_past_stays_closed() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    send(&mut conn, lesson, 1, pose("d1", &["a"], &[]), false, noon()).unwrap();
    let marked = send(
        &mut conn,
        lesson,
        2,
        with(pose("d2", &["b"], &[]), json!([answer("a", "wrong")])),
        false,
        noon() + MINUTE,
    )
    .unwrap();
    strike(&mut conn, &marked.answers[0].id, true, noon() + 2 * MINUTE).unwrap();
    assert_eq!(
        facts::open_task(&conn, lesson).as_deref(),
        Some("d2 (b), posed as the source poses it")
    );
    assert_eq!(
        text_of(&conn, "SELECT ref FROM tasks WHERE closed_turn IS NULL"),
        [r#"Text("d2")"#]
    );
}

#[test]
fn a_strike_is_a_row_beside_the_answer_and_the_answer_stays() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    let marked = send(
        &mut conn,
        lesson,
        1,
        json!({"message": "answer", "answers": [answer("a", "wrong")]}),
        false,
        noon(),
    )
    .unwrap();
    let id = marked.answers[0].id.clone();
    assert!(strike(&mut conn, &id, true, noon()).unwrap());
    assert!(!strike(&mut conn, &id, true, noon()).unwrap());
    assert!(strike(&mut conn, &id, false, noon()).unwrap());
    assert!(!strike(&mut conn, &id, false, noon()).unwrap());
    assert!(strike(&mut conn, &id, true, noon()).unwrap());
    assert_eq!(
        text_of(
            &conn,
            "SELECT struck FROM answer_strikes ORDER BY strike_no"
        ),
        ["Integer(1)", "Integer(0)", "Integer(1)"]
    );
    let kept: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM main.answers) + (SELECT count(*) FROM main.answer_items)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 2);
    assert!(conn.execute("DELETE FROM answer_strikes", []).is_err());
    assert!(
        conn.execute("UPDATE answer_strikes SET struck = 0", [])
            .is_err()
    );
    assert!(
        strike(&mut conn, "a_nothing", true, noon())
            .unwrap_err()
            .contains("no answer a_nothing")
    );
}

#[test]
fn a_struck_mark_cannot_be_corrected_and_says_why() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    let marked = send(
        &mut conn,
        lesson,
        1,
        json!({"message": "answer", "answers": [answer("a", "wrong")]}),
        false,
        noon(),
    )
    .unwrap();
    let id = marked.answers[0].id.clone();
    strike(&mut conn, &id, true, noon() + MINUTE).unwrap();
    let refused = send(
        &mut conn,
        lesson,
        2,
        json!({"message": "talk", "correct": [{"answer": id, "item": "a", "mark": "right"}]}),
        false,
        noon() + 2 * MINUTE,
    )
    .err()
    .expect("there is no mark to correct");
    assert!(refused.contains("was no answer"), "{refused}");
}

#[test]
fn the_tutor_is_told_once_that_a_mark_was_struck_or_put_back() {
    let mut conn = store::in_memory().unwrap();
    let lesson = THREADS[0];
    send(&mut conn, lesson, 1, pose("d1", &["a"], &[]), false, noon()).unwrap();
    let marked = send(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [answer("a", "wrong")]}),
        false,
        noon() + MINUTE,
    )
    .unwrap();
    let id = marked.answers[0].id.clone();
    assert_eq!(news(&conn, lesson), None);
    strike(&mut conn, &id, true, noon() + 2 * MINUTE).unwrap();
    assert_eq!(
        news(&conn, lesson).as_deref(),
        Some(format!(" The learner says these marks were no answer, and they count for nothing: {id} on d1, a wrong.").as_str())
    );
    assert_eq!(news(&conn, THREADS[1]), None);
    let said = facts::turn_facts(&conn, None, lesson, noon() + 3 * MINUTE, false);
    assert!(said.iter().any(|(_, line)| line.contains("Open task: d1")));
    assert!(said.iter().any(|(_, line)| line.contains("were no answer")));
    strike(&mut conn, &id, false, noon() + 3 * MINUTE).unwrap();
    assert_eq!(news(&conn, lesson), None);
    strike(&mut conn, &id, true, noon() + 4 * MINUTE).unwrap();
    send(
        &mut conn,
        lesson,
        3,
        json!({"message": "talk"}),
        false,
        noon() + 5 * MINUTE,
    )
    .unwrap();
    assert_eq!(news(&conn, lesson), None);
    strike(&mut conn, &id, false, noon() + 6 * MINUTE).unwrap();
    assert!(
        news(&conn, lesson)
            .unwrap()
            .contains("put these marks back")
    );
}
