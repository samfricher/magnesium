use proptest::prelude::*;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::strike;
use crate::record::book::{Book, NO_MAP, Rows};
use crate::record::check::Prepared;
use crate::record::commit::{Committed, Sent, write};
use crate::record::rules::FOREVER;
use crate::record::said::Said;
use crate::record::schedule::Schedule;
use crate::record::{adapt, evidence, facts, noticed, store};
use crate::sql::Sql;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
const NOON: i64 = 1_800_032_400_000;
const WAITS: [i64; 4] = [2 * MINUTE, 50 * MINUTE, 7 * 60 * MINUTE, DAY];
const THREADS: [&str; 2] = ["claude:one", "claude:two"];
const ITEMS: [&str; 4] = ["a", "b", "c", "d"];
const POSED: [&str; 2] = ["as_source", "new_setting"];

#[derive(Clone, Copy, Debug)]
enum Struck {
    Never,
    AtOnce,
    AtTheEnd,
}

#[derive(Clone, Debug)]
struct Given {
    item: usize,
    mark: &'static str,
    slip: bool,
    helped: bool,
    named: bool,
    source: &'static str,
    showed: Option<(usize, &'static str)>,
    struck: Struck,
}

#[derive(Clone, Debug)]
struct Step {
    thread: usize,
    wait: usize,
    answers: Vec<Given>,
    task: Option<(usize, usize, usize)>,
    explained: Option<usize>,
    fix: Option<(usize, &'static str, Option<&'static str>)>,
    reply_later: bool,
}

struct Lesson {
    conn: Connection,
    whole: bool,
    answers: Vec<Option<(String, Given)>>,
}

fn given() -> impl Strategy<Value = Given> {
    let mark = prop_oneof![3 => Just("right"), 2 => Just("wrong")];
    let saw = prop_oneof![Just("used"), Just("gap")];
    let struck = prop_oneof![3 => Just(Struck::Never), 1 => Just(Struck::AtOnce), 1 => Just(Struck::AtTheEnd)];
    let how = (any::<bool>(), proptest::bool::weighted(0.15), any::<bool>());
    let showed = proptest::option::weighted(0.4, (0..2_usize, saw));
    (0..4_usize, mark, how, source(), showed, struck).prop_map(
        |(item, mark, (slip, helped, named), source, showed, struck)| Given {
            item,
            mark,
            slip,
            helped,
            named,
            source,
            showed,
            struck,
        },
    )
}

fn source() -> impl Strategy<Value = &'static str> {
    prop_oneof![3 => Just("closed"), 1 => Just("open")]
}

fn step() -> impl Strategy<Value = Step> {
    let thread = prop_oneof![4 => Just(0_usize), 1 => Just(1)];
    let task = proptest::option::of((0..3_usize, 0..4_usize, 0..2_usize));
    let mark = prop_oneof![Just("right"), Just("wrong")];
    let fix = (0..12_usize, mark, proptest::option::of(source()));
    (
        thread,
        0..WAITS.len(),
        proptest::collection::vec(given(), 0..3),
        task,
        proptest::option::weighted(0.3, 0..4_usize),
        proptest::option::weighted(0.25, fix),
        any::<bool>(),
    )
        .prop_map(
            |(thread, wait, answers, task, explained, fix, reply_later)| Step {
                thread,
                wait,
                answers,
                task,
                explained,
                fix,
                reply_later,
            },
        )
}

fn send(conn: &Connection, thread: &str, more: bool, request: Value, at: i64) -> Committed {
    let rows = Rows::read(conn, "", FOREVER).unwrap();
    send_after(conn, rows, thread, more, request, at)
}

fn send_after(
    conn: &Connection,
    rows: Rows,
    thread: &str,
    more: bool,
    request: Value,
    at: i64,
) -> Committed {
    let turns: i64 = conn.value("SELECT count(*) FROM turns", []).unwrap();
    let sent = Sent {
        thread,
        request: &serde_json::from_value(request).unwrap(),
        said: Said::default(),
        target: None,
        id: format!("t{turns}"),
        event: None,
        reported: false,
        adds_to: more.then_some(turns),
        now_ms: at,
    };
    write(conn, &NO_MAP, rows, sent, Prepared::default()).unwrap()
}

fn set(reference: &str, items: &[&str], posed: &str) -> Value {
    json!({"explained": [], "task": {"ref": reference, "items": items, "posed": posed}})
}

impl Lesson {
    fn new(whole: bool) -> Self {
        Self {
            conn: store::in_memory().unwrap(),
            whole,
            answers: Vec::new(),
        }
    }

    fn step(&mut self, step: &Step, at: i64) {
        let thread = THREADS[step.thread];
        let whole = self.whole;
        let kept = |given: &Given| whole || matches!(given.struck, Struck::Never);
        let mut reply = match step.task {
            Some((nth, item, posed)) => {
                let items = [ITEMS[item], ITEMS[(item + nth) % 4]];
                set(
                    ["d1", "d2", "d3"][nth],
                    &items[..nth.clamp(1, 2)],
                    POSED[posed],
                )
            }
            None => json!({"explained": []}),
        };
        if let Some(item) = step.explained {
            reply["explained"] = json!([ITEMS[item]]);
        }
        let mut request = json!({"message": "talk", "answers": [], "noticed": []});
        let answers = step.answers.iter().enumerate();
        for (nth, given) in answers.filter(|(_, given)| kept(given)) {
            let wrong = given.mark == "wrong" && !given.helped;
            let error = wrong.then_some(if given.slip { "slip" } else { "gap" });
            let named = match given.named && nth == 0 {
                true if step.answers.len() == 1 => None,
                true => Some("d1".to_owned()),
                false => Some(format!("own{nth}")),
            };
            let list = request["answers"].as_array_mut().unwrap();
            list.push(json!({
                "ref": named, "posed": "as_source", "source": given.source,
                "help": if given.helped { "hint" } else { "none" },
                "items": [{"item": ITEMS[given.item], "mark": given.mark, "error": error}],
            }));
            if let Some((item, saw)) = given.showed {
                let list = request["noticed"].as_array_mut().unwrap();
                let item = ITEMS[nth * 2 + item];
                list.push(
                    json!({"item": item, "saw": saw, "words": "seen in it", "in_answer": named.as_deref().unwrap_or("it")}),
                );
            }
        }
        let fixed = step
            .fix
            .and_then(|(nth, mark, source)| Some((self.answers.get(nth)?.as_ref()?, mark, source)));
        if let Some(((id, given), mark, source)) = fixed
            && matches!(given.struck, Struck::Never)
        {
            request["correct"] =
                json!([{"answer": id, "item": ITEMS[given.item], "mark": mark, "source": source}]);
        }
        let made = if step.reply_later {
            let made = send(&self.conn, thread, false, request, at);
            send(&self.conn, thread, true, json!({"reply": reply}), at + 1000);
            made
        } else {
            request["reply"] = reply;
            send(&self.conn, thread, false, request, at)
        };
        let mut ids = made.answers.into_iter().map(|made| made.answer.id);
        for given in &step.answers {
            let made = kept(given).then(|| (ids.next().unwrap(), given.clone()));
            self.answers.push(made);
        }
    }

    fn strike(&mut self, when: fn(Struck) -> bool, struck: bool, at: i64) {
        for (id, given) in self.answers.iter().flatten() {
            if when(given.struck) {
                strike(&mut self.conn, id, struck, at).unwrap();
            }
        }
    }
}

fn derived(conn: &Connection, now: i64) -> Vec<String> {
    let kept = |sql: &str| conn.value::<String>(sql, []).unwrap();
    let mut out = vec![
        kept(
            "SELECT json_group_array(json_array(a.turn_no, a.at_ms, a.ref, k.ref, m.item, m.mark, m.outcome, m.why, m.error))
               FROM (SELECT * FROM marks ORDER BY answer_no, item) m
               JOIN answers a ON a.answer_no = m.answer_no LEFT JOIN tasks k ON k.task_no = a.task_no",
        ),
        kept(
            "SELECT json_group_array(json_array(k.turn_no, k.ref, k.posed, k.closed_turn, i.item))
               FROM tasks k JOIN (SELECT * FROM task_items ORDER BY task_no, item) i ON i.task_no = k.task_no",
        ),
    ];
    let rows = Rows::read(conn, "", now).unwrap();
    let book = Book::of(conn, &rows, &NO_MAP, now);
    let schedule = Schedule::of(&book, None);
    out.push(schedule.to_json().to_string());
    out.push(evidence::errors(&book).to_string());
    out.push(format!("{:?}", adapt::read(&book, None)));
    out.push(format!("{:?}", noticed::forms(&book)));
    for thread in THREADS {
        out.extend(facts::state_lines(&schedule, thread, Some(false)));
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_struck_answer_leaves_the_record_as_if_it_had_never_been_given_and_comes_back_whole(
        steps in proptest::collection::vec(step(), 2..10)
    ) {
        let (mut whole, mut never) = (Lesson::new(true), Lesson::new(false));
        let mut at = NOON;
        for step in &steps {
            at += WAITS[step.wait];
            whole.step(step, at);
            never.step(step, at);
            whole.strike(|struck| matches!(struck, Struck::AtOnce), true, at + MINUTE);
        }
        let now = at + 5 * MINUTE;
        let before = derived(&whole.conn, now);
        whole.strike(|struck| matches!(struck, Struck::AtTheEnd), true, now);
        prop_assert_eq!(derived(&whole.conn, now), derived(&never.conn, now));
        whole.strike(|struck| matches!(struck, Struck::AtTheEnd), false, now);
        prop_assert_eq!(derived(&whole.conn, now), before);
    }
}

#[test]
fn an_answer_struck_beside_another_leaves_what_the_other_showed() {
    let plan = |struck: bool| {
        let mut conn = store::in_memory().unwrap();
        let ask = |item| json!({"message": "talk", "reply": set("d1", &[item], "new_setting")});
        send(&conn, THREADS[0], false, ask("c"), NOON);
        let mut answers = vec![
            json!({"ref": "d1", "items": [{"item": "c", "mark": "right"}], "help": "none", "source": "closed"}),
        ];
        if struck {
            answers.push(json!({"ref": "own", "items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}));
        }
        let answered = json!({"message": "answer", "answers": answers,
            "noticed": [{"item": "b", "saw": "used", "words": "used it to finish", "in_answer": "d1"}]});
        let made = send(&conn, THREADS[0], false, answered, NOON + MINUTE);
        send(&conn, THREADS[0], false, ask("b"), NOON + 2 * MINUTE);
        if struck {
            strike(&mut conn, &made.answers[1].answer.id, true, NOON + DAY).unwrap();
        }
        let rows = Rows::read(&conn, "", NOON + DAY).unwrap();
        let book = Book::of(&conn, &rows, &NO_MAP, NOON + DAY);
        book.items()["b"].state.clone()
    };
    assert_eq!(plan(true).passes.len(), 1);
    assert_eq!(plan(true), plan(false));
}

#[test]
fn a_turn_kept_by_another_process_while_an_answer_is_checked_counts_for_its_mark() {
    let folder = std::env::temp_dir().join(crate::ids::new_id("two-turns").unwrap());
    std::fs::create_dir(&folder).unwrap();
    let open = || store::prepare(Connection::open(folder.join("record.sqlite")).unwrap()).unwrap();
    let (ours, theirs) = (open(), open());
    let read = Rows::read(&ours, "", FOREVER).unwrap();
    let taught = json!({"message": "talk", "reply": {"explained": ["c"]}});
    send(&theirs, THREADS[1], false, taught, NOON);
    let answered = json!({"message": "answer", "answers": [
        {"ref": "own", "items": [{"item": "c", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]});
    send_after(&ours, read, THREADS[0], false, answered, NOON + MINUTE);
    let outcome: String = ours.value("SELECT outcome FROM marks", []).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(outcome, "practised");
}

#[test]
fn a_strike_judges_later_marks_by_the_source_known_when_they_were_given() {
    let mut conn = store::in_memory().unwrap();
    let answer = |day: i64, mark: &str, source: &str| {
        let error = (mark == "wrong").then_some("slip");
        let answers = json!([{"ref": "own", "items": [{"item": "a", "mark": mark, "error": error}],
            "help": "none", "source": source, "posed": "as_source"}]);
        let request = json!({"message": "answer", "answers": answers});
        let made = send(&conn, THREADS[0], false, request, NOON + day * DAY);
        made.answers[0].answer.id.clone()
    };
    let first = answer(0, "wrong", "closed");
    let second = answer(3, "right", "open");
    answer(6, "wrong", "closed");
    let last = "SELECT error FROM marks ORDER BY answer_no DESC LIMIT 1";
    assert_eq!(conn.value::<String>(last, []).unwrap(), "gap");
    let fix = json!([{"answer": second, "item": "a", "mark": "right", "source": "closed"}]);
    let request = json!({"message": "talk", "correct": fix});
    send(&conn, THREADS[0], false, request, NOON + 7 * DAY);
    strike(&mut conn, &first, true, NOON + 8 * DAY).unwrap();
    assert_eq!(conn.value::<String>(last, []).unwrap(), "slip");
}

#[test]
fn the_first_strike_of_a_record_counts_in_a_connection_opened_before_it() {
    let folder = std::env::temp_dir().join(crate::ids::new_id("first-strike").unwrap());
    std::fs::create_dir(&folder).unwrap();
    let open = || store::prepare(Connection::open(folder.join("record.sqlite")).unwrap()).unwrap();
    let (ours, mut theirs) = (open(), open());
    let answered = json!({"message": "answer", "answers": [
        {"ref": "own", "items": [{"item": "c", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]});
    let made = send(&ours, THREADS[0], false, answered, NOON);
    strike(&mut theirs, &made.answers[0].answer.id, true, NOON + MINUTE).unwrap();
    let left = Rows::read(&ours, "", FOREVER).unwrap().answers.len();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(left, 0);
}
