use crate::support::lesson::{Lesson, course, first_day, marked, task, with};
use chrono::Days;
use serde_json::{Value, json};

const TWO_TOPICS: [(&str, &str); 7] = [
    ("idea", "a"),
    ("idea", "b"),
    ("idea", "c"),
    ("question", "a1"),
    ("question", "a2"),
    ("question", "b1"),
    ("question", "b2"),
];

fn two_topics(days: u64) -> Lesson {
    let link = |item: &str, uses: &str| json!({"item": item, "uses": [uses]});
    let slot = |title: &str, marks: u32, items: [&str; 2]| json!({"title": title, "marks": marks, "sure": "certain", "items": items, "why": "every paper"});
    course(
        days,
        &TWO_TOPICS,
        json!({
            "links": [link("outline.a1", "outline.a"), link("outline.a2", "outline.a"),
                      link("outline.b1", "outline.b"), link("outline.b2", "outline.b")],
            "forecast": {"slots": [slot("A", 10, ["outline.a1", "outline.a2"]), slot("B", 30, ["outline.b1", "outline.b2"])]},
        }),
    )
}

#[test]
fn the_line_opens_every_topic_before_it_repeats_one_and_brings_a_miss_back_ahead_of_more_new_work()
{
    let l = two_topics(20);
    assert_eq!(
        l.line(),
        [
            "new outline.b1",
            "new outline.a1",
            "new outline.c",
            "new outline.b2"
        ],
        "the question worth most first, each topic once"
    );
    assert_eq!(l.answers_alone("outline.b1", "wrong"), "missed");
    assert_eq!(l.due_in("outline.b1"), 1);
    assert_eq!(l.line()[0], "new outline.a1");
    l.answers_alone("outline.a1", "right");
    l.days(1);
    assert_eq!(
        l.line(),
        [
            "new outline.c",
            "again outline.b1",
            "new outline.b2",
            "new outline.a2"
        ]
    );
    let map = l.read(&["map", "--target", "m"]);
    let on_the_map = |item: &str, facts: [&str; 3]| {
        let mut rows = map["items"].as_array().unwrap().iter();
        let row = rows.find(|row| row["id"] == item).unwrap();
        facts.map(|fact| row["evidence"][fact].clone())
    };
    let facts = ["passes", "missed", "due"];
    assert_eq!(
        on_the_map("outline.b1", facts),
        [json!(0), json!(1), json!(true)]
    );
    assert_eq!(
        on_the_map("outline.a1", facts),
        [json!(1), json!(0), json!(false)]
    );
    let told = l.teaches(json!({"explained": []}))["state"].to_string();
    assert!(told.contains("(2) again: outline.b1 (B1)"), "{told}");
}

#[test]
fn a_wish_for_no_review_checks_drops_what_was_right_and_never_a_miss() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits, no review checks please");
    l.turn(
        json!({"message": "talk", "standing": [{"words": "no review checks", "no_checks": true}]}),
    );
    l.replies("Fine.");
    l.says("go on");
    l.asks(&["a"]);
    l.replies("Do a.");
    l.says("2");
    l.answers(marked("a", "right"));
    l.replies("Now b.");
    l.says("go on");
    l.asks(&["b"]);
    l.replies("Do b.");
    l.says("3");
    l.answers(marked("b", "wrong"));
    l.days(9);
    assert_eq!(l.line(), ["again b"]);
    let due = |item: &str| l.plan(item)["due_now"] == true;
    assert_eq!((due("a"), due("b")), (false, true));
}

#[test]
fn each_pass_waits_longer_a_miss_comes_back_tomorrow_and_an_unsure_answer_sooner_than_a_sure_one() {
    let after = |passes: usize, sure: &str| {
        let l = Lesson::new();
        for _ in 0..passes {
            l.asks(&["a"]);
            l.wait(5);
            l.answers(with(marked("a", "right"), json!({"confidence": sure})));
            l.days(l.due_in("a") as u64);
        }
        l.asks(&["a"]);
        l.wait(5);
        l.answers(with(marked("a", "right"), json!({"confidence": sure})));
        l.due_in("a")
    };
    let sure: Vec<i64> = (0..3).map(|passes| after(passes, "sure")).collect();
    assert!(sure.is_sorted_by(|a, b| a < b), "{sure:?}");
    assert!(after(1, "unsure") < sure[1]);
}

#[test]
fn before_a_test_a_check_never_waits_past_it_and_on_the_last_day_a_miss_is_due_in_two_hours() {
    let l = course(12, &[("idea", "a"), ("idea", "b")], json!({}));
    for _ in 0..4 {
        l.answers_alone("outline.a", "right");
        let wait = l.due_in("outline.a");
        let left = (first_day() + Days::new(12) - l.today()).num_days();
        assert!(wait <= left, "due in {wait} days with {left} left");
        l.days(wait as u64);
    }
    let l = course(1, &[("idea", "a"), ("idea", "b")], json!({}));
    l.answers_alone("outline.a", "wrong");
    let due = |l: &Lesson| l.plan("outline.a")["due_now"] == true;
    l.wait(60);
    assert!(!due(&l));
    l.wait(61);
    assert!(due(&l));
}

#[test]
fn a_cut_leaves_the_plan_a_set_aside_waits_for_the_next_sitting_and_either_can_come_back() {
    let l = two_topics(20);
    let leave = |item: &str, choice: &str| {
        l.turn(json!({"message": "talk", "leave": [{"item": item, "choice": choice}]}))
    };
    l.answers_alone("outline.a1", "wrong");
    l.answers_alone("outline.b1", "wrong");
    l.days(1);
    leave("outline.b1", "cut");
    leave("outline.a1", "set_aside");
    let line = l.line();
    assert!(!line.iter().any(|entry| entry.contains(".b1")), "{line:?}");
    assert!(!line.iter().any(|entry| entry.contains(".a1")), "{line:?}");
    l.days(1);
    let line = l.line();
    assert!(line.contains(&"again outline.a1".into()), "{line:?}");
    assert!(!line.iter().any(|entry| entry.contains(".b1")), "{line:?}");
    let scope = json!([{"ref": "outline.b1", "state": "in"}]);
    let later = format!("{} 09:00", first_day() + Days::new(60));
    l.tool("course_map", json!({"action": "write", "target": "n", "facts": {"label": "Final", "at": later}, "scope": scope}));
    let other = l.read(&["schedule", "--target", "n"])["items"].to_string();
    assert!(
        other.contains("outline.b1"),
        "cut from one test only: {other}"
    );
}

#[test]
fn a_right_answer_to_a_question_steadies_what_it_uses_and_a_miss_warns_of_what_rests_on_it() {
    let l = two_topics(40);
    l.answers_alone("outline.a", "right");
    l.days(2);
    let alone = l.due_in("outline.a");
    l.answers_alone("outline.a1", "right");
    assert!(
        l.due_in("outline.a") > alone,
        "credit from the question that uses it"
    );
    assert_eq!(l.passes("outline.a"), 1);
    l.days(1);
    l.asks(&["outline.b"]);
    l.wait(5);
    let told = l.answers(marked("outline.b", "wrong"));
    let risk = told["foundation_risk"].to_string();
    assert!(
        risk.contains("outline.b1") && risk.contains("outline.b2"),
        "{told}"
    );
}

#[test]
fn an_idea_is_asked_in_the_form_never_tried_and_two_look_alikes_come_back_to_back() {
    let form = |name: &str| json!({"kind": "form", "title": name.to_uppercase(), "ref": name, "parent": "outline.a"});
    let l = course(
        30,
        &[("idea", "a"), ("idea", "b"), ("idea", "c")],
        json!({"links": [{"item": "outline.b", "confusable_with": ["outline.c"]}]}),
    );
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "items": [form("plain"), form("backwards")]}),
    );
    for item in ["outline.a", "outline.b", "outline.c"] {
        l.answers_alone(item, "wrong");
    }
    l.days(1);
    let queue = l.read(&["schedule"])["sitting"]["queue"].clone();
    let mut queue = queue.as_array().unwrap().iter();
    let asked = queue.find(|entry| entry["item"] == "outline.a").unwrap();
    assert_eq!(asked["form"], "outline.a.plain");
    let told = l.starts();
    let pair = told
        .lines()
        .find(|line| line.starts_with("Easily confused"));
    assert!(
        pair.is_some_and(|line| line.contains("outline.b (B)") && line.contains("outline.c (C)")),
        "{told}"
    );
    assert_eq!(l.line().len(), 4);
}

#[test]
fn an_item_that_becomes_another_takes_its_marks_along_and_a_removed_one_leaves_the_list() {
    let l = course(
        30,
        &[("idea", "a"), ("idea", "b"), ("idea", "c"), ("idea", "d")],
        json!({}),
    );
    l.answers_alone("outline.a", "right");
    l.answers_alone("outline.b", "wrong");
    let becomes = |from: &str, to: &str, gone: &[&str]| {
        l.tool("course_map", json!({"action": "write", "target": "m", "move_items": {from: to}, "remove_items": gone}))
    };
    becomes("outline.a", "outline.d", &["outline.a", "outline.b"]);
    becomes("outline.d", "outline.c", &["outline.d"]);
    assert_eq!(l.passes("outline.c"), 1);
    assert_eq!(
        (l.plan("outline.a"), l.plan("outline.b")),
        (Value::Null, Value::Null)
    );
    l.days(1);
    let refused = l.refused(json!({"message": "talk", "reply": task(&["outline.b"])}));
    assert!(refused.contains("outline.b"), "{refused}");
}

#[test]
fn an_opening_task_is_written_with_its_key_before_it_is_posed_and_given_back_then() {
    let l = two_topics(20);
    l.answers_alone("outline.a1", "wrong");
    l.days(1);
    let opening =
        json!({"ref": "o1", "items": ["outline.a1"], "text": "Find the slope.", "key": "It is 3."});
    l.turn(json!({"message": "talk", "opening": [opening]}));
    let told = l.teaches(json!({"explained": [], "task": {"ref": "o1", "items": ["outline.a1"], "posed": "new_setting"}}));
    let written = &told["written"];
    assert_eq!(
        (&written["task"], &written["key"]),
        (&json!("Find the slope."), &json!("It is 3."))
    );
    let refused = l.refused(json!({"message": "talk", "end_sitting": true, "opening": [opening]}));
    assert!(refused.contains("end_sitting takes none"), "{refused}");
}

#[test]
fn a_paper_in_the_plan_is_set_whole_and_leaves_the_line_when_it_is_answered() {
    let block = json!({"title": "Mock A", "tasks": ["outline.a1", "outline.b1"], "minutes": 60, "opens_with": "paper"});
    let l = course(20, &TWO_TOPICS, json!({"blocks": [block]}));
    let papers = || {
        let queue = l.read(&["schedule"])["sitting"]["queue"].clone();
        let papers = queue.as_array().unwrap().iter();
        let papers = papers.map(|entry| entry["paper"].clone());
        papers
            .filter(|paper| *paper != json!([]))
            .collect::<Vec<_>>()
    };
    assert_eq!(papers(), [json!(["outline.a1", "outline.b1"])]);
    l.asks(&["outline.a1", "outline.b1"]);
    l.wait(50);
    let parts = [
        json!({"item": "outline.a1", "mark": "right"}),
        json!({"item": "outline.b1", "mark": "right"}),
    ];
    l.answers(json!({"items": parts, "help": "none", "source": "closed"}));
    assert_eq!(papers(), Vec::<Value>::new());
    assert!(!l.line().concat().contains("new outline.a1"));
}

#[test]
fn once_a_block_is_done_the_line_and_the_next_lesson_follow_the_block_after_it() {
    let names = ["a", "b", "a2", "a3", "b2", "b3"];
    let kind = |name: &str| if name.len() == 1 { "idea" } else { "question" };
    let item =
        |kind: &str, name: &str| json!({"kind": kind, "title": name.to_uppercase(), "ref": name});
    let mut items: Vec<Value> = names.iter().map(|name| item(kind(name), name)).collect();
    items.extend([item("task", "d1"), item("task", "d2")]);
    let link = |item: &str, idea: &str| json!({"item": item, "uses": [idea]});
    let scope = names.map(|name| json!({"ref": format!("outline.{name}"), "state": "in"}));
    let block =
        |task: &str, minutes: u32| json!({"title": task, "tasks": [task], "minutes": minutes});
    let l = Lesson::mapped(json!({
        "target": "m",
        "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
        "items": items,
        "links": [link("task.d1", "outline.a"), link("outline.a2", "outline.a"), link("outline.a3", "outline.a"),
                  link("task.d2", "outline.b"), link("outline.b2", "outline.b"), link("outline.b3", "outline.b")],
        "scope": scope,
        "blocks": [block("task.d1", 10), block("task.d2", 90)],
    }));
    assert_eq!(l.line()[2..], ["new outline.a2", "new outline.b2"]);
    l.answers_alone("task.d1", "right");
    let second = ["new task.d2", "new outline.b2", "new outline.a2"];
    assert_eq!(l.line()[..3], second);
    l.days(1);
    l.says("hello again");
    let state = l.turn(json!({"message": "talk"}))["state"].to_string();
    let at = |item: &str| {
        state
            .find(item)
            .unwrap_or_else(|| panic!("{item}: {state}"))
    };
    assert!(at("outline.b2") < at("outline.a2"), "{state}");
}

#[test]
fn openings_posed_together_as_one_paper_are_no_longer_waiting_and_one_never_asked_still_is() {
    let l = two_topics(20);
    let opening = |name: &str, item: &str| json!({"ref": name, "items": [item], "text": format!("Text of {name}."), "key": "3"});
    l.turn(json!({"message": "talk", "opening": [
        opening("w3.q1", "outline.a1"), opening("W3.q2", "outline.b1"), opening("w3.q3", "outline.c")]}));
    let paper = json!({"ref": "w3", "items": ["outline.a1", "outline.b1"], "posed": "as_source"});
    l.teaches(json!({"explained": [], "task": paper}));
    l.moves_to("second");
    let told = l.starts();
    assert!(told.contains("Text of w3.q3."), "{told}");
    for posed in ["w3.q1", "W3.q2"] {
        assert!(!told.contains(&format!("Text of {posed}.")), "{told}");
    }
}

#[test]
fn an_item_that_moved_keeps_what_was_shown_put_aside_and_marked_under_its_old_id() {
    let items = [
        ("idea", "a"),
        ("idea", "b"),
        ("idea", "c"),
        ("idea", "d"),
        ("idea", "e"),
        ("idea", "f"),
    ];
    let l = course(30, &items, json!({}));
    let moves = |from: &str, to: &str| {
        l.tool("course_map", json!({"action": "write", "target": "m", "move_items": {from: to}, "remove_items": [from]}));
    };
    l.teaches(json!({"explained": [{"item": "outline.a", "form": ""}]}));
    moves("outline.a", "outline.b");
    assert_eq!(l.answers_alone("outline.b", "right"), "practised");

    l.asks(&["outline.c"]);
    let marked_c = l.answers(marked("outline.c", "wrong"));
    l.turn(json!({"message": "talk", "leave": [{"item": "outline.e", "choice": "set_aside"}]}));
    moves("outline.c", "outline.d");
    moves("outline.e", "outline.f");
    let told = l.turn(json!({"message": "talk", "dispute": [{"item": "outline.d"}]}));
    assert!(told["disputed"]["marks"].is_array(), "{told}");
    let fix = json!({"answer": marked_c["answer"], "item": "outline.d", "mark": "right"});
    l.turn(json!({"message": "talk", "correct": [fix]}));
    assert_eq!(l.outcome("outline.c"), "pass");

    l.moves_to("second");
    let told = l.starts();
    assert!(
        told.contains("Set aside, to come back to: outline.f."),
        "{told}"
    );
    l.wait(5);
    l.answers_alone("outline.f", "right");
    l.moves_to("third");
    let told = l.starts();
    assert!(!told.contains("Set aside"), "{told}");
}

#[test]
fn a_mark_corrected_under_the_id_two_items_became_is_corrected_on_both() {
    for (used, into) in [
        (["outline.a", "outline.b"], "outline.c"),
        (["outline.a", "outline.c"], "outline.c"),
    ] {
        let ideas = [("idea", "a"), ("idea", "b"), ("idea", "c")];
        let l = course(30, &ideas, json!({}));
        l.asks(&used);
        let wrong = used.map(|item| json!({"item": item, "mark": "wrong"}));
        let marked = l.answers(json!({"items": wrong, "help": "none", "source": "closed"}));
        for from in used.iter().filter(|item| **item != into) {
            l.tool("course_map", json!({"action": "write", "target": "m", "move_items": {*from: into}, "remove_items": [from]}));
        }
        let fix = json!({"answer": marked["answer"], "item": into, "mark": "right"});
        l.turn(json!({"message": "talk", "correct": [fix]}));
        assert_eq!(used.map(|item| l.outcome(item)), ["pass", "pass"]);
    }
}

#[test]
fn a_form_that_uses_another_idea_due_again_is_asked_once() {
    let form = json!({"kind": "form", "title": "PLAIN", "ref": "plain", "parent": "outline.a"});
    let uses = json!([{"item": "outline.a.plain", "uses": ["outline.b"]}]);
    let l = course(30, &[("idea", "a"), ("idea", "b")], json!({}));
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "items": [form], "links": uses}),
    );
    for item in ["outline.a", "outline.b"] {
        l.answers_alone(item, "wrong");
    }
    l.days(1);
    let queue = l.read(&["schedule"])["sitting"]["queue"].clone();
    assert_eq!(queue.as_array().unwrap().len(), 1, "{queue}");
    assert_eq!(queue[0]["carries"], json!(["outline.b"]), "{queue}");
}

#[test]
fn a_missed_idea_is_not_put_off_with_the_task_the_tutor_worked() {
    let l = two_topics(20);
    l.answers_alone("outline.a", "wrong");
    l.days(1);
    l.teaches(json!({"explained": [], "worked": ["outline.a1", "outline.a2"]}));
    let line = l.line();
    assert!(line.contains(&"again outline.a".to_owned()), "{line:?}");
}

#[test]
fn a_question_whose_solution_was_given_is_not_done_and_waits_behind_all_that_is_left() {
    let link = |item: &str, uses: &str| json!({"item": item, "uses": [uses]});
    let block = |title: &str, tasks: &[&str]| json!({"title": title, "tasks": tasks, "minutes": 20, "note": "why it is here"});
    let l = course(
        20,
        &[
            ("idea", "a"),
            ("idea", "b"),
            ("idea", "c"),
            ("question", "a1"),
            ("question", "b1"),
        ],
        json!({
            "links": [link("outline.a1", "outline.a"), link("outline.b1", "outline.b")],
            "blocks": [block("First", &["outline.a1", "outline.b1"]), block("Second", &["outline.c"])],
        }),
    );
    l.asks(&["outline.a1"]);
    l.wait(2);
    l.turn(json!({"message": "explain", "reply": {"explained": [], "worked": ["outline.a1"]}}));
    l.days(1);
    let opened = l.starts() + &l.says("hello again");
    assert!(!opened.contains("Open task"), "{opened}");
    let line = l.line();
    assert_eq!(line.last().unwrap(), "given outline.a1", "{line:?}");
    assert_eq!(
        line.iter().filter(|one| one.contains("outline.a1")).count(),
        1
    );
    assert!(line.contains(&"new outline.b1".to_owned()), "{line:?}");
    let told = l.turn(json!({"message": "talk"}))["state"].to_string();
    assert!(told.contains("Solution given and never answered"), "{told}");

    let home = l.e.json(&["_internal", "home"]);
    assert_eq!(
        home["plans"][0]["blocks"][0],
        json!({"title": "First", "done": false, "solutions_given": 1})
    );
    let close =
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": l.today()}]});
    let moved = l.tool("course_map", close)["rolled_forward"].to_string();
    assert!(
        moved.contains("outline.b1") && !moved.contains("outline.a1"),
        "{moved}"
    );

    l.says("give me that one again");
    l.asks(&["outline.a1"]);
    l.says("it is 4");
    l.answers(marked("outline.a1", "right"));
    assert!(!l.line().concat().contains("given"), "{:?}", l.line());
    assert_eq!(
        l.e.json(&["_internal", "home"])["plans"][0]["blocks"][0]["solutions_given"],
        0
    );
}

#[test]
fn the_solution_of_an_open_task_closes_it_however_the_task_was_named() {
    let set = |name: &str| json!({"explained": [], "task": {"ref": name, "items": ["outline.a"], "posed": "as_source"}});
    for (named, solved, closes) in [
        ("drill1", "task.drill1", true),
        ("Outline.A1", "outline.a1", true),
        ("outline.a1.b", "outline.a1", true),
        ("outline.a1", "outline.a2", false),
        ("outline.a.plain", "outline.a", false),
    ] {
        let l = course(20, &TWO_TOPICS, json!({}));
        let drill = json!({"kind": "task", "title": "Drill", "ref": "drill1"});
        l.tool(
            "course_map",
            json!({"action": "write", "target": "m", "items": [drill]}),
        );
        l.says("go on");
        l.teaches(set(named));
        l.says("show me how");
        l.teaches(json!({"explained": [], "worked": [solved]}));
        let open = l.says("and now?").contains("Open task");
        assert_eq!(open, !closes, "{named} after the solution of {solved}");
    }
}

#[test]
fn a_solution_given_after_an_answer_leaves_the_task_done_in_a_block_written_as_closed() {
    let l = two_topics(20);
    l.answers_alone("outline.a1", "wrong");
    l.wait(5);
    l.teaches(json!({"explained": [], "worked": ["outline.a1"]}));
    l.wait(5);
    let blocks = json!([
        {"title": "First", "tasks": ["outline.a1"], "minutes": 20, "done": l.today()},
        {"title": "Second", "tasks": ["outline.b1"], "minutes": 20},
    ]);
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "blocks": blocks}),
    );
    let home = l.e.json(&["_internal", "home"]);
    assert_eq!(home["plans"][0]["blocks"][0]["solutions_given"], 0);
}

#[test]
fn the_planner_sees_what_had_its_solution_given_and_the_form_only_it_asked() {
    let form = json!({"kind": "form", "title": "Plain", "ref": "plain", "parent": "outline.a"});
    let l = course(20, &TWO_TOPICS, json!({}));
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "items": [form],
            "links": [{"item": "outline.a1", "uses": ["outline.a.plain"]}],
            "blocks": [{"title": "First", "tasks": ["outline.a1"], "minutes": 20},
                       {"title": "Second", "tasks": ["outline.b1"], "minutes": 20}]}),
    );
    l.wait(5);
    l.teaches(json!({"explained": [], "worked": ["outline.a1"]}));
    let read = || l.tool("course_map", json!({"action": "read", "target": "m"}));
    let open = read();
    assert_eq!(open["solutions_given"]["tasks"][0]["task"], "outline.a1");
    assert_eq!(open["forms"]["no_task"], json!([]), "{open}");
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "blocks_done": [{"n": 1, "done": l.today()}]}),
    );
    let closed = read();
    assert_eq!(closed["solutions_given"]["tasks"][0]["block"], 1);
    assert_eq!(closed["forms"]["no_task"], json!(["outline.a.plain"]));
}

#[test]
fn work_named_by_its_number_or_its_part_is_not_set_again() {
    let named = |title: &str, name: &str| json!({"kind": "exercise", "title": title, "ref": name});
    let scope = [
        "a", "ex", "x1", "x2", "e18.q2", "x3a", "x3b", "x4a", "x4b", "thm5.2",
    ];
    let scope = scope.map(|name| json!({"ref": format!("outline.{name}"), "state": "in"}));
    let l = Lesson::mapped(json!({
        "target": "m",
        "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
        "items": [{"kind": "idea", "title": "A", "ref": "a"}, {"kind": "idea", "title": "Expectation", "ref": "ex"}, named("Exercise 7.2(a)", "x4a"), named("Exercise 7.2(b)", "x4b"), named("Exercise 9.81", "x1"), named("Exercise 9.8", "x2"), named("Question 2", "e18.q2"),
                  named("Exercise 7.1(a)", "x3a"), named("Exercise 7.1(b)", "x3b"), named("The long proof", "Thm 5.2")],
        "scope": scope,
    }));
    for reference in [
        "ex9.81",
        "outline.e18.q2a",
        "ex 7.1b",
        "ex 7.2 (b)",
        "thm5.2",
        "exam 9.8",
        "outline.x2.4",
    ] {
        l.answers(json!({"ref": reference, "items": [{"item": "outline.a", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}));
        l.days(1);
    }
    let line = l.line();
    for left in ["new outline.x2", "new outline.x3a", "new outline.x4a"] {
        assert!(line.contains(&left.to_owned()), "{left}: {line:?}");
    }
    for done in ["x1", "e18.q2", "x3b", "x4b", "thm5.2"] {
        let done = format!("new outline.{done}");
        assert!(!line.contains(&done.to_owned()), "{line:?}");
    }
}

#[test]
fn a_right_answer_on_a_real_test_that_was_helped_comes_back_sooner_than_one_done_alone() {
    let due_after = |how: Value| {
        let l = Lesson::new();
        l.says("the quiz went well");
        let test = json!({"kind": "test", "test": "Quiz 1", "sat_on": "2027-01-11"});
        l.answers(with(with(marked("a", "right"), test), how));
        l.due_in("a")
    };
    let alone = due_after(json!({}));
    for how in [json!({"help": "hint"}), json!({"source": "open"})] {
        assert!(due_after(how.clone()) < alone, "{how}");
    }
}

#[test]
fn what_is_held_never_takes_an_untried_form_or_the_place_of_untried_work() {
    let l = two_topics(20);
    l.answers_alone("outline.c", "right");
    l.days(l.due_in("outline.c") as u64);
    l.answers_alone("outline.c", "right");
    l.days(l.due_in("outline.c") as u64);
    assert_eq!(l.plan("outline.c")["due_now"], true);
    let line = l.line();
    assert!(!line.contains(&"due outline.c".to_owned()), "{line:?}");
    let l = course(20, &[("idea", "a"), ("idea", "b")], json!({}));
    let form = json!({"kind": "form", "title": "F", "ref": "f", "parent": "outline.a"});
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "items": [form]}),
    );
    l.answers_alone("outline.a", "right");
    l.days(l.due_in("outline.a") as u64);
    let line = l.line();
    assert!(line.contains(&"new outline.a.f".to_owned()), "{line:?}");
}

#[test]
fn on_the_last_day_a_miss_is_asked_again_until_it_is_right_after_a_rest() {
    let l = course(1, &[("idea", "a"), ("idea", "b")], json!({}));
    let due = |l: &Lesson| l.plan("outline.a")["due_now"] == true;
    l.answers_alone("outline.a", "wrong");
    l.answers_alone("outline.a", "right");
    l.answers_alone("outline.a", "right");
    l.wait(121);
    assert!(due(&l), "right twice only while it was fresh");
    l.answers_alone("outline.a", "right");
    l.wait(121);
    assert!(!due(&l), "right after a rest");
}

#[test]
fn a_sitting_holds_no_more_than_the_time_their_questions_really_take() {
    let items = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];
    let l = course(10, &items.map(|name| ("idea", name)), json!({}));
    assert_eq!(l.line().len(), 5);
    for item in ["outline.a", "outline.b", "outline.c"] {
        l.asks(&[item]);
        l.wait(5);
        l.answers(marked(item, "right"));
        l.wait(25);
    }
    l.asks(&["outline.d"]);
    assert_eq!(l.line().len(), 4, "half an hour each, not five minutes");
}

fn a_drill_on_one_idea() -> Lesson {
    let drill = json!({"kind": "task", "title": "Drill", "ref": "d1"});
    let l = course(20, &[("idea", "a"), ("idea", "b")], json!({}));
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "items": [drill],
            "links": [{"item": "task.d1", "uses": ["outline.a"]}],
            "blocks": [{"title": "First", "tasks": ["task.d1"], "minutes": 20}]}),
    );
    l.wait(1);
    l
}

#[test]
fn a_test_question_done_with_help_or_open_notes_cancels_no_work_and_only_a_changed_one_settles() {
    let sat = |l: &Lesson, how: Value| {
        let test = json!({"kind": "test", "test": "Quiz", "sat_on": l.today()});
        l.answers(with(with(marked("outline.a", "right"), test), how));
    };
    let drill = "new task.d1".to_owned();
    for (how, skipped) in [
        (json!({}), true),
        (json!({"source": null}), true),
        (json!({"source": "open"}), false),
        (json!({"source": "peeked"}), false),
        (json!({"help": "hint"}), false),
        (json!({"posed": "step_supplied"}), false),
    ] {
        let l = a_drill_on_one_idea();
        sat(&l, how.clone());
        assert_eq!(!l.line().contains(&drill), skipped, "{how}");
        assert_eq!(l.passes("outline.a"), usize::from(skipped), "{how}");
    }

    let settled = |how: Value| {
        let l = a_drill_on_one_idea();
        for _ in 0..2 {
            sat(&l, how.clone());
            l.days(1);
        }
        l.plan("outline.a")["settled"] == true
    };
    assert!(!settled(
        json!({"posed": "new_setting", "source": "open", "help": "hint"})
    ));
    assert!(!settled(json!({"posed": "as_source"})));
    assert!(settled(json!({"posed": "new_setting"})));
}

#[test]
fn a_planned_drill_is_not_set_once_it_or_all_it_asks_is_cut_nor_in_the_sitting_it_was_set_aside() {
    let drill = "new task.d1".to_owned();
    let leave = |item: &str, choice: &str| {
        let l = a_drill_on_one_idea();
        assert!(l.line().contains(&drill), "{:?}", l.line());
        l.turn(json!({"message": "talk", "leave": [{"item": item, "choice": choice}]}));
        l.wait(2);
        l
    };
    for cut in ["task.d1", "outline.a"] {
        let l = leave(cut, "cut");
        l.days(1);
        assert!(!l.line().contains(&drill), "{cut}: {:?}", l.line());
    }
    let l = leave("outline.a", "cut");
    let named = json!([{"ref": "task.d1", "state": "in"}]);
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "scope": named}),
    );
    assert!(l.line().contains(&drill), "{:?}", l.line());
    let l = leave("task.d1", "set_aside");
    assert_eq!(l.line(), ["new outline.b"]);
    l.days(1);
    assert!(l.line().contains(&drill), "{:?}", l.line());
}

#[test]
fn a_miss_put_right_only_while_it_was_fresh_comes_back_while_other_work_is_untried() {
    for (days, rest) in [(1, 121), (20, 24 * 60)] {
        let l = course(days, &[("idea", "a"), ("idea", "b")], json!({}));
        l.answers_alone("outline.a", "wrong");
        l.answers_alone("outline.a", "right");
        l.answers_alone("outline.a", "right");
        l.wait(rest);
        assert_eq!(l.line(), ["new outline.b", "again outline.a"]);
    }
}

#[test]
fn how_sure_they_were_is_held_against_the_first_later_answer_from_memory() {
    let later = |answers: &[Value]| {
        let l = course(20, &[("idea", "a")], json!({}));
        let sure = json!({"confidence": "sure"});
        for how in std::iter::once(&sure).chain(answers) {
            l.asks(&["outline.a"]);
            l.wait(5);
            l.answers(with(marked("outline.a", "right"), how.clone()));
            l.days(1);
        }
        let sure = l.read(&["map", "--target", "m"])["sureness"][0].clone();
        (sure["asked_later"].clone(), sure["held"].clone())
    };
    let peeked = json!({"source": "peeked"});
    let unsaid = json!({"source": null});
    let helped = json!({"help": "step"});
    let wrong = json!({"items": [{"item": "outline.a", "mark": "wrong"}]});
    assert_eq!(later(std::slice::from_ref(&peeked)), (json!(0), json!(0)));
    assert_eq!(later(&[unsaid, helped, json!({})]), (json!(1), json!(1)));
    assert_eq!(later(&[peeked, wrong, json!({})]), (json!(1), json!(0)));
}
