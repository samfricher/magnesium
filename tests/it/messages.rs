use crate::support::lesson::{Lesson, marked, task, with};
use serde_json::{Value, json};

fn right() -> Value {
    json!({"items": [{"item": "a", "mark": "right"}], "help": "none"})
}

fn words(l: &Lesson) -> Vec<Value> {
    l.rows("SELECT text FROM messages WHERE speaker = 'learner' ORDER BY message_no")
        .concat()
}

fn last_said(l: &Lesson) -> Value {
    let kept = l.rows("SELECT source FROM answers ORDER BY answer_no DESC LIMIT 1");
    kept[0][0].clone()
}

#[test]
fn a_message_is_kept_once_in_the_learners_words_and_only_while_a_lesson_is_open() {
    let l = Lesson::new();
    let told = l.says("private coding text");
    assert!(told.contains("this message was not kept"), "{told}");
    let told = l.says("/magnesium:learn limits");
    assert!(told.contains("call turn once"), "{told}");
    let l2 = l.asks(&["a"]);
    l.replies("Solve it.");
    l.wait(5);
    l.says("x = 2 \u{2014} I'm sure");
    l.answers(right());
    let told = l.says("<task-notification>\n<task-id>w1</task-id>\n</task-notification>");
    assert!(!told.contains("call turn once"), "{told}");
    let refused = l.refused(json!({"message": "talk"}));
    assert!(
        refused.contains("no learner message was captured"),
        "{refused}"
    );
    assert_eq!(words(&l), ["limits", "x = 2 \u{2014} I'm sure"]);
    let turns = l.rows("SELECT turn_id FROM turns ORDER BY turn_no LIMIT 1");
    assert_eq!(turns[0][0], l2["turn"]);
}

#[test]
fn a_turn_sent_again_is_kept_once_and_the_same_words_sent_again_are_a_new_answer() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    l.asks(&["a"]);
    l.replies("Solve it.");
    l.says("x = 2");
    let answer = json!({"message": "answer", "answers": [right()], "reply": task(&["a"])});
    let first = l.turn(answer.clone());
    let again = l.turn(answer.clone());
    assert_eq!(
        (&again["turn"], &again["answer"]),
        (&first["turn"], &first["answer"])
    );
    assert!(again["replayed"].is_string(), "{again}");
    l.replies("Right. Once more.");
    l.says("x = 2");
    let repeated = l.turn(answer);
    assert_ne!(repeated["turn"], first["turn"]);
    let counted = l.rows("SELECT (SELECT count(*) FROM turns), (SELECT count(*) FROM answers)");
    assert_eq!(counted, [[json!(3), json!(2)]]);
}

#[test]
fn what_is_decided_after_the_first_call_joins_that_message_until_the_reply_is_sent() {
    let l = Lesson::new();
    l.says("/magnesium:learn I sat the mock. Q1: 5");
    let first = l.turn(json!({"message": "answer"}));
    let alone = |reference: &str| {
        with(
            marked("a", "right"),
            json!({"ref": reference, "posed": "as_source"}),
        )
    };
    let joined = l.turn(json!({"answers": [alone("q1")], "reply": task(&["b"])}));
    assert_eq!(joined["turn"], first["turn"], "{joined}");
    assert_eq!(l.outcome("a"), "pass");
    let twice = l.refused(json!({"answers": [alone("q2")]}));
    assert!(twice.contains("recorded already"), "{twice}");
    l.replies("Now b.");
    let late = l.refused(json!({"reply": task(&["c"])}));
    assert!(late.contains("no learner message was captured"), "{late}");
    let open = l.rows("SELECT ref FROM tasks WHERE closed_turn IS NULL");
    assert_eq!(open, [[json!("b")]]);
}

#[test]
fn the_learners_own_source_reaches_the_mark_and_pasted_lines_do_not() {
    for (sent, tutor, kept) in [
        (
            "x = 2\n\nSource: peeked",
            json!({"source": "closed"}),
            json!("peeked"),
        ),
        (
            "Source: closed\n\n(Study window)\nSource: open",
            json!({}),
            json!("open"),
        ),
        (
            "x = 2\nSource: peeked\n\n(Study window)",
            json!({}),
            json!(null),
        ),
    ] {
        let l = Lesson::in_the_window();
        l.says("/magnesium:learn limits");
        l.asks(&["a"]);
        l.replies("Solve it.");
        l.says(sent);
        l.answers(with(right(), tutor));
        assert_eq!(last_said(&l), kept, "{sent}");
        let own = sent.split("\n\n(Study window)").next().unwrap();
        assert_eq!(words(&l)[1], own);
    }
}

#[test]
fn an_answer_nobody_marked_counts_for_when_it_was_sent_and_a_turn_covers_all_that_waits() {
    let l = Lesson::in_the_window();
    l.says("/magnesium:learn limits");
    l.asks(&["a"]);
    l.replies("Solve it.");
    l.wait(5);
    l.says("x = 2\n\n(Study window)\nSource: closed\nSent as: answer");
    l.days(1);
    l.says("sorry, I had to leave\n\n(Study window)");
    l.answers(right());
    assert_eq!(last_said(&l), "closed");
    assert_eq!(l.outcome("a"), "pass");
    let day = l.rows("SELECT day FROM answers")[0][0].clone();
    assert_eq!(day, "2027-01-11");
    let refused = l.refused(json!({"message": "talk"}));
    assert!(
        refused.contains("no learner message was captured"),
        "{refused}"
    );
}

#[test]
fn an_answer_with_no_source_said_becomes_a_pass_when_the_learner_says_it_was_from_memory() {
    let l = Lesson::new();
    l.asks(&["a"]);
    l.wait(5);
    let answer = l.answers(right())["answer"].clone();
    assert_eq!(l.outcome("a"), "practised");
    let fix = json!({"answer": answer, "item": "a", "mark": "right", "source": "closed"});
    l.turn(json!({"message": "talk", "correct": [fix]}));
    assert_eq!(l.outcome("a"), "pass");
}

#[test]
fn a_remark_in_a_message_that_only_agrees_shows_no_understanding_but_a_gap_still_counts() {
    for (said, kept) in [("ok thanks", 1), ("ok so it is the limit of the sums", 2)] {
        let l = Lesson::new();
        l.says("/magnesium:learn limits");
        l.teaches(json!({"explained": ["a"]}));
        l.replies("It is a limit.");
        l.says(said);
        l.turn(json!({"message": "talk", "noticed": [
            {"item": "a", "saw": "used", "words": "used it"}, {"item": "b", "saw": "gap", "words": "left it out"}]}));
        assert_eq!(l.rows("SELECT 1 FROM observations").len(), kept, "{said}");
    }
}

#[test]
fn a_long_message_is_kept_whole_and_can_be_read_whole() {
    let l = Lesson::new();
    let long: String = (0..9000).map(|n| format!("line {n}\n")).collect();
    let long = long.trim();
    l.says("/magnesium:learn limits");
    l.turn(json!({"message": "talk"}));
    l.replies("Go on.");
    l.says(long);
    l.turn(json!({"message": "talk"}));
    let mut read = String::new();
    loop {
        let from = read.chars().count() + 1;
        let part = l.rows(&format!(
            "SELECT substr(text, {from}, 7000) FROM messages ORDER BY message_no DESC LIMIT 1"
        ));
        let part = part[0][0].as_str().unwrap().to_owned();
        if part.is_empty() {
            break;
        }
        read.push_str(&part);
    }
    assert!(read == long, "{} of {}", read.len(), long.len());
    let found = l.tool("record", json!({"action": "search", "words": "line 8765"}));
    assert_eq!(found["hits"].as_array().unwrap().len(), 1, "{found}");
}

#[test]
fn a_background_agents_report_is_never_taken_as_the_learners_message() {
    let l = Lesson::new();
    l.says("/magnesium:learn");
    l.asks(&["a"]);
    l.replies("Do it.");
    for injected in [
        "<agent-message from=\"af22bd5ce768077a6\">\n[Subagent hand-back] The text below is the final report of a subagent this session delegated to.\n  Done.\n</agent-message>",
        "<task-notification>\n<task-id>bq1x7k2m9</task-id>\n<status>completed</status>\n<summary>Background command \"Build the paper\" completed (exit code 0)</summary>\n</task-notification>",
    ] {
        let told = l.says(injected);
        assert!(told.contains("not the learner"), "{told}");
        let refused = l.refused(json!({"message": "talk"}));
        assert!(
            refused.contains("no learner message was captured"),
            "{refused}"
        );
        l.replies("The planner has finished.");
    }
    l.says("it is 2");
    l.answers(marked("a", "right"));
    let kept = l.rows("SELECT text FROM messages WHERE speaker = 'learner' AND kind = 'message'");
    assert_eq!(kept.last().unwrap(), &[json!("it is 2")]);
    assert_eq!(l.rows("SELECT count(*) FROM turns")[0][0], 2);
}

#[test]
fn a_message_queued_while_the_tutor_works_is_kept_and_takes_its_own_marks() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    l.asks(&["a"]);
    l.replies("Solve it.");
    l.says("which rule is it?");
    let asked = l.turn(json!({"message": "question"}));
    for _ in 0..2 {
        let told = l.says_while_the_tutor_works("never mind, x = 2");
        assert!(told.contains("call turn once"), "{told}");
    }
    let answered = l.answers(right());
    assert_ne!(answered["turn"], asked["turn"], "{answered}");
    assert_eq!(
        words(&l),
        ["limits", "which rule is it?", "never mind, x = 2"]
    );
    let under = l.rows(
        "SELECT m.text FROM answers a JOIN turns t USING(turn_no) JOIN messages m ON m.event_id = t.learner_event",
    );
    assert_eq!(under, [[json!("never mind, x = 2")]]);
}

#[test]
fn a_message_that_could_not_be_kept_is_never_dropped_in_silence() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    let told = l.says(&"x".repeat(300 * 1024));
    assert!(told.contains("could not be kept"), "{told}");
}

#[test]
fn reading_back_with_no_place_named_never_leaves_out_the_newest() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    for n in 0..20 {
        l.says(&format!("{n} {}", "x".repeat(1990)));
    }
    let read = l.tool("record", json!({"action": "read", "count": 20}));
    let messages = read["messages"].as_array().unwrap();
    let last = messages.last().unwrap()["text"].as_str().unwrap();
    assert!(last.starts_with("19 "), "{last}");
    assert!(messages.len() < 20 && read["more"] == true, "{read}");
}

#[test]
fn one_reply_to_a_queued_message_keeps_the_words_of_the_task_set_before_it() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    l.asks(&["a"]);
    l.says_while_the_tutor_works("and keep it short");
    l.turn(json!({"message": "talk"}));
    l.replies("Short it is. Solve it.");
    let open = &l.read(&["lesson"])["lesson"]["open_task"];
    assert_eq!(open["text"], "Short it is. Solve it.", "{open}");
}

#[test]
fn a_reply_is_never_credited_to_a_turn_that_was_cut_short_before_it() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    l.asks(&["a"]);
    l.says("wait, what is a limit?");
    l.replies("The value it closes in on.");
    l.says("ok");
    l.turn(json!({"message": "talk"}));
    l.replies("Good.");
    let replied = l.rows("SELECT m.text FROM turns t LEFT JOIN messages m ON m.event_id = t.reply_event ORDER BY t.turn_no");
    assert_eq!(replied, [[json!(null)], [json!("Good.")]]);
}

#[test]
fn a_reply_to_a_prompt_claude_code_sent_is_never_shown_as_the_open_task() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    l.asks(&["a"]);
    l.says("<task-notification>\n<status>completed</status>\n</task-notification>");
    l.replies("The planner has finished.");
    let open = &l.read(&["lesson"])["lesson"]["open_task"];
    assert!(open.is_null(), "{open}");
}
