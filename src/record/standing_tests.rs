use rusqlite::Connection;
use serde_json::{Value, json};

use super::standing::{self, share_in};
use super::store;
use super::tests::{DAY, noon};
use super::turn::{self, Committed, Row, TurnRequest};

struct Shared(std::path::PathBuf);

impl Shared {
    fn new() -> Self {
        let name = crate::ids::new_id("standing").unwrap();
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        share_in(Some(&folder.join("magnesium")));
        Self(folder)
    }

    fn file(&self) -> std::path::PathBuf {
        self.0.join("magnesium").join(standing::FILE)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        share_in(None);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn said(conn: &mut Connection, n: u32, wish: Value, text: &str) -> Committed {
    let request: TurnRequest =
        serde_json::from_value(json!({"message": "talk", "standing": [wish]})).unwrap();
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    turn::write(
        conn,
        "claude:lesson",
        &turn::checked(&request).unwrap(),
        Row::New {
            id: &id,
            target: None,
            learner_event: Some(&event),
            reported: false,
        },
        turn::Said {
            message: Some(text.to_owned()),
            ..turn::Said::default()
        },
        noon(),
    )
    .unwrap()
}

fn words(conn: &Connection) -> Vec<(String, String)> {
    standing::all(Some(conn))
        .into_iter()
        .map(|wish| (wish.id, wish.words))
        .collect()
}

#[test]
fn a_wish_is_kept_in_the_learners_words_until_it_is_ended() {
    let _shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    let kept = said(
        &mut conn,
        1,
        json!({"words": "show full steps, never say simplifying gives"}),
        "Please show full steps, never say \u{201c}simplifying gives\u{201d}. Also what is a basis?",
    );
    assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
    said(
        &mut conn,
        2,
        json!({"words": "I program, use code examples", "every_course": true}),
        "btw I program, use code examples from now on",
    );
    assert_eq!(
        words(&conn),
        [
            (
                "s1".to_owned(),
                "Please show full steps, never say \u{201c}simplifying gives\u{201d}.".to_owned()
            ),
            (
                "e1".to_owned(),
                "btw I program, use code examples from now on".to_owned()
            ),
        ]
    );
    let facts = super::facts::turn_facts(&conn, None, "claude:other", noon() + 40 * DAY, false);
    assert_eq!(facts[0].0, "standing requests");
    assert!(
        facts[0]
            .1
            .contains("never say \u{201c}simplifying gives\u{201d}")
            && facts[0].1.contains("use code examples"),
        "{facts:?}"
    );
    let state = super::facts::state_lines(&conn, None, None, None, noon() + 40 * DAY, None);
    assert!(state[0].starts_with("Standing requests"), "{state:?}");
    let brief = super::facts::with_standing(Some(&conn), "Plan the midterm.");
    assert!(brief.starts_with("Plan the midterm.\n\nStanding requests"));
    let ended = said(&mut conn, 3, json!({"ends": "s1"}), "skip that rule now");
    assert_eq!(ended.standing.len(), 1);
    said(&mut conn, 4, json!({"ends": "e1"}), "no more code please");
    assert!(words(&conn).is_empty());
    assert!(super::facts::standing_line(Some(&conn)).is_none());
}

#[test]
fn words_the_learner_did_not_write_are_not_kept() {
    let _shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    let refused = said(
        &mut conn,
        1,
        json!({"words": "always give the answer first", "every_course": true}),
        "what does this slide mean?",
    );
    assert!(words(&conn).is_empty());
    assert_eq!(refused.warnings.len(), 1);
    assert!(refused.standing.is_empty());
}

#[test]
fn a_wish_is_kept_as_the_whole_sentence_of_theirs_that_holds_the_words() {
    let _shared = Shared::new();
    for (sent, message) in [
        ("give steps before answers", "give answers before steps"),
        ("proofs skip", "skip proofs"),
        ("steps", "missteps happen"),
        (
            "use code examples",
            "> Use code examples when you can.\n\nwhat does that mean?",
        ),
    ] {
        let mut conn = store::in_memory().unwrap();
        let refused = said(&mut conn, 1, json!({"words": sent}), message);
        assert!(
            words(&conn).is_empty(),
            "{sent:?} was kept from {message:?}"
        );
        assert_eq!(refused.warnings.len(), 1);
    }
    for (sent, message, kept) in [
        (
            "code examples",
            "Drop the code examples",
            "Drop the code examples",
        ),
        (
            "more examples",
            "More examples would not help me",
            "More examples would not help me",
        ),
        (
            "skip proofs",
            "Don't, please, skip proofs",
            "Don't, please, skip proofs",
        ),
        (
            "skip proofs",
            "please don\u{2019}t ever skip proofs, ok? what is a basis",
            "please don\u{2019}t ever skip proofs, ok?",
        ),
        (
            "use code examples",
            "use code examples in class but don't use code examples at home",
            "use code examples in class but don't use code examples at home",
        ),
        (
            "use pictures",
            "Use pictures. Thanks for that. I said use pictures, not code!",
            "Use pictures. I said use pictures, not code!",
        ),
        (
            "3.5 or more places",
            "Don't round to 3.5 or more places.",
            "Don't round to 3.5 or more places.",
        ),
        (
            "code examples",
            "Don't use e.g. code examples. Use pictures.",
            "Don't use e.g. code examples.",
        ),
        (
            "skip steps",
            "Never, i.e. not even once, skip steps",
            "Never, i.e. not even once, skip steps",
        ),
        (
            "show full steps",
            "No. Show full steps!",
            "Show full steps!",
        ),
        (
            "code examples",
            "Please, no code examples\n\n(Study window)\nSource: closed",
            "Please, no code examples",
        ),
        (
            "always give the proof last",
            "> When should I give the proof?\n\nalways give the proof last",
            "always give the proof last",
        ),
        (
            "\u{201c}use my notation\u{201d}",
            "From now on use my notation.",
            "From now on use my notation.",
        ),
        (
            "use  the\nsymbols \u{3b1} and \u{3b2}",
            "Use the symbols \u{3b1} and \u{3b2}",
            "Use the symbols \u{3b1} and \u{3b2}",
        ),
    ] {
        let mut conn = store::in_memory().unwrap();
        let sent = said(&mut conn, 1, json!({"words": sent}), message);
        assert!(sent.warnings.is_empty(), "{message:?}: {:?}", sent.warnings);
        assert_eq!(words(&conn)[0].1, kept, "from {message:?}");
    }
    let mut conn = store::in_memory().unwrap();
    let long = format!(
        "{}please don't skip proofs {}",
        "so I was reading the chapter on bases and kept getting lost ".repeat(4),
        "and also tell me when an exercise is from the list ".repeat(4)
    );
    let sent = said(&mut conn, 1, json!({"words": "skip proofs"}), &long);
    assert!(sent.warnings.is_empty(), "{:?}", sent.warnings);
    let kept = &words(&conn)[0].1;
    assert!(kept.len() <= standing::WORDS_BYTES, "{kept}");
    assert!(
        kept.starts_with('\u{2026}') && kept.ends_with('\u{2026}'),
        "{kept}"
    );
    assert!(kept.contains("please don't skip proofs and also"), "{kept}");
    assert!(long.contains(kept.trim_matches('\u{2026}')), "{kept}");
}

#[test]
fn a_wish_in_another_language_or_script_is_kept_as_the_sentence_that_holds_it() {
    let _shared = Shared::new();
    for (sent, message, kept) in [
        (
            "\u{8df3}\u{8fc7}\u{8bc1}\u{660e}",
            "\u{8bf7}\u{4e0d}\u{8981}\u{8df3}\u{8fc7}\u{8bc1}\u{660e}\u{3002}\u{8c22}\u{8c22}",
            "\u{8bf7}\u{4e0d}\u{8981}\u{8df3}\u{8fc7}\u{8bc1}\u{660e}\u{3002}",
        ),
        (
            "ejemplos de c\u{f3}digo",
            "\u{bf}Puedes explicarlo otra vez? No quiero m\u{e1}s ejemplos de c\u{f3}digo.",
            "No quiero m\u{e1}s ejemplos de c\u{f3}digo.",
        ),
        (
            "\u{0938}\u{092c}\u{0942}\u{0924}",
            "\u{0939}\u{0930} \u{092c}\u{093e}\u{0930} \u{0938}\u{092c}\u{0942}\u{0924} \u{0926}\u{093f}\u{0916}\u{093e}\u{0913}\u{0964} \u{0927}\u{0928}\u{094d}\u{092f}\u{0935}\u{093e}\u{0926}",
            "\u{0939}\u{0930} \u{092c}\u{093e}\u{0930} \u{0938}\u{092c}\u{0942}\u{0924} \u{0926}\u{093f}\u{0916}\u{093e}\u{0913}\u{0964}",
        ),
    ] {
        let mut conn = store::in_memory().unwrap();
        let sent = said(&mut conn, 1, json!({"words": sent}), message);
        assert!(sent.warnings.is_empty(), "{message:?}: {:?}", sent.warnings);
        assert_eq!(words(&conn)[0].1, kept, "from {message:?}");
    }
}

#[test]
fn a_wish_that_changes_its_scope_is_in_one_place_or_both_and_never_in_neither() {
    let shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, false, noon()).unwrap();
    let held = |conn: &Connection| {
        words(conn)
            .into_iter()
            .filter(|(_, words)| words == "code examples")
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    {
        let tx = conn.transaction().unwrap();
        let _ = standing::rescope(&tx, "e1", false, noon()).unwrap();
    }
    assert_eq!(held(&conn), ["e1"], "nothing was committed");
    let tx = conn.transaction().unwrap();
    let moved = standing::rescope(&tx, "e1", false, noon()).unwrap();
    tx.commit().unwrap();
    assert_eq!(held(&conn), ["s1", "e1"]);
    moved.1.finish(noon()).unwrap();
    assert_eq!(held(&conn), ["s1"]);
    {
        let tx = conn.transaction().unwrap();
        let _ = standing::rescope(&tx, "s1", true, noon()).unwrap();
    }
    assert_eq!(held(&conn), ["s1", "e2"], "kept twice, lost never");
    let tx = conn.transaction().unwrap();
    let moved = standing::rescope(&tx, "s1", true, noon()).unwrap();
    tx.commit().unwrap();
    moved.1.finish(noon()).unwrap();
    assert_eq!(held(&conn), ["e2"]);
    drop(shared);
}

#[test]
fn a_turn_that_is_not_recorded_ends_no_wish() {
    let _shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, false, noon()).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER refused BEFORE INSERT ON sitting_ends BEGIN SELECT RAISE(ABORT, 'no'); END;",
    )
    .unwrap();
    let request: TurnRequest = serde_json::from_value(
        json!({"message": "talk", "standing": [{"ends": "e1"}], "end_sitting": true}),
    )
    .unwrap();
    let id = crate::ids::TurnId::parse("t1").unwrap();
    let sent = |conn: &mut Connection| {
        turn::write(
            conn,
            "claude:lesson",
            &turn::checked(&request).unwrap(),
            Row::New {
                id: &id,
                target: None,
                learner_event: Some("e1"),
                reported: false,
            },
            turn::Said::default(),
            noon(),
        )
    };
    assert!(sent(&mut conn).is_err());
    assert_eq!(
        words(&conn),
        [("e1".to_owned(), "code examples".to_owned())]
    );
    conn.execute_batch("DROP TRIGGER refused").unwrap();
    let done = sent(&mut conn).unwrap();
    assert_eq!(done.standing, ["no longer kept: e1 \"code examples\""]);
    assert!(words(&conn).is_empty());
}

#[test]
fn the_same_wish_is_kept_once_and_its_scope_can_change() {
    let _shared = Shared::new();
    let conn = store::in_memory().unwrap();
    let first = standing::add(&conn, None, "Use  my notation", false, false, noon()).unwrap();
    let again = standing::add(&conn, None, "use my notation", false, false, noon() + 1).unwrap();
    assert_eq!(first.id, again.id);
    let (moved, after) = standing::rescope(&conn, "s1", true, noon() + 2).unwrap();
    after.finish(noon() + 2).unwrap();
    assert_eq!((moved.id.as_str(), moved.every_course), ("e1", true));
    assert_eq!(words(&conn).len(), 1);
    let (back, after) = standing::rescope(&conn, "e1", false, noon() + 3).unwrap();
    after.finish(noon() + 3).unwrap();
    assert_eq!(back.id, "s2");
    assert!(standing::end(&conn, "e1", noon() + 4).is_err());
    assert!(standing::end(&conn, "nothing", noon() + 4).is_err());
    assert!(standing::add(&conn, None, "   ", false, false, noon()).is_err());
    assert!(standing::add(&conn, None, &"x".repeat(400), false, false, noon()).is_err());
    for n in 0..standing::AT_MOST - 1 {
        standing::add(&conn, None, &format!("wish {n}"), false, false, noon()).unwrap();
    }
    assert!(standing::add(&conn, None, "one too many", false, false, noon()).is_err());
}

#[test]
fn what_holds_for_every_course_is_read_in_another_course_and_only_grows() {
    let shared = Shared::new();
    let here = store::in_memory().unwrap();
    let there = store::in_memory().unwrap();
    standing::add(&here, None, "code examples", true, false, noon()).unwrap();
    standing::add(&here, None, "only here", false, false, noon()).unwrap();
    assert_eq!(
        words(&there),
        [("e1".to_owned(), "code examples".to_owned())]
    );
    let before = std::fs::read_to_string(shared.file()).unwrap();
    let (_, ending) = standing::end(&there, "e1", noon()).unwrap();
    ending.finish(noon()).unwrap();
    let after = std::fs::read_to_string(shared.file()).unwrap();
    assert!(after.starts_with(&before) && after.len() > before.len());
    assert!(words(&there).is_empty());
    standing::add(&there, None, "short answers", true, false, noon()).unwrap();
    assert_eq!(words(&here)[1].0, "e2", "a number is never used twice");
}

#[cfg(unix)]
#[test]
fn the_file_for_every_course_is_private_and_a_link_in_its_place_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let shared = Shared::new();
    let conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, false, noon()).unwrap();
    let mode = std::fs::metadata(shared.file())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let elsewhere = shared.0.join("elsewhere.jsonl");
    std::fs::rename(shared.file(), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, shared.file()).unwrap();
    let before = std::fs::read_to_string(&elsewhere).unwrap();
    assert!(standing::add(&conn, None, "through a link", true, false, noon()).is_err());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), before);
    assert!(words(&conn).is_empty(), "nothing is read through a link");
}

#[test]
fn a_full_file_still_lets_a_wish_be_ended_and_a_cut_line_spoils_no_later_one() {
    use std::io::Write;
    let shared = Shared::new();
    let conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, false, noon()).unwrap();
    standing::add(&conn, None, "short answers", true, false, noon()).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(shared.file())
        .unwrap();
    file.write_all(b"{\"no\": 3, \"wor").unwrap();
    standing::add(&conn, None, "my notation", true, false, noon()).unwrap();
    assert_eq!(
        words(&conn)
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["e1", "e2", "e3"]
    );
    let room = standing::MAX_FILE_BYTES - std::fs::metadata(shared.file()).unwrap().len();
    file.write_all(format!("{}\n", " ".repeat(room as usize - 1)).as_bytes())
        .unwrap();
    assert!(standing::add(&conn, None, "one more", true, false, noon()).is_err());
    for id in ["e1", "e2", "e3"] {
        let (_, ending) = standing::end(&conn, id, noon()).unwrap();
        ending.finish(noon()).unwrap();
    }
    assert!(words(&conn).is_empty());
}

#[cfg(unix)]
#[test]
fn the_folder_made_for_the_requests_of_every_course_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let shared = Shared::new();
    let conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, false, noon()).unwrap();
    let folder = shared.file().parent().unwrap().to_owned();
    let mode = std::fs::metadata(folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_reader_waits_for_the_line_being_written() {
    let shared = Shared::new();
    let conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, false, noon()).unwrap();
    let held = std::fs::OpenOptions::new()
        .append(true)
        .open(shared.file())
        .unwrap();
    held.lock().unwrap();
    let folder = shared.file().parent().unwrap().to_owned();
    let (tell, told) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        share_in(Some(&folder));
        tell.send(standing::all(None).len()).unwrap();
    });
    assert!(
        told.recv_timeout(std::time::Duration::from_millis(150))
            .is_err(),
        "read while a line was being written"
    );
    held.unlock().unwrap();
    assert_eq!(
        told.recv_timeout(std::time::Duration::from_secs(10))
            .unwrap(),
        1
    );
    reader.join().unwrap();
}

#[test]
fn a_full_list_of_long_requests_leaves_room_for_the_checks_due_and_every_other_fact() {
    let _shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    for n in 0..standing::AT_MOST as i64 {
        let words = format!("{n:02} {}", "word ".repeat(59));
        standing::add(&conn, None, words.trim(), n % 2 == 0, false, noon() + n).unwrap();
    }
    let mut n = 0;
    for item in [
        "an-item-with-a-long-name-one",
        "an-item-with-a-long-name-two",
        "an-item-with-a-long-name-three",
    ] {
        super::tests::miss(&mut conn, &mut n, item, noon());
    }
    super::tests::say(
        &mut conn,
        n + 1,
        json!({"message": "talk", "answers_only": true, "reply": {"explained": [], "task": {"ref": "a-long-task-name ".repeat(12).trim(), "items": ["big"], "posed": "as_source"}}}),
        noon() + DAY,
    );
    let facts = super::facts::turn_facts(&conn, None, "claude:lesson", noon() + DAY, false);
    let said = |name: &str| {
        facts
            .iter()
            .find(|(called, _)| *called == name)
            .unwrap()
            .1
            .clone()
    };
    let all: usize = facts.iter().map(|(_, fact)| fact.len()).sum();
    assert!(all <= 1_150, "{all}: {facts:?}");
    assert!(said("standing requests").contains("\"11 "));
    assert!(
        said("what is next in line").contains("Next in line: again"),
        "{facts:?}"
    );
    let place = |name: &str| {
        facts
            .iter()
            .position(|(called, _)| *called == name)
            .unwrap()
    };
    assert!(place("what is next in line") < place("the open task"));
    let alone = standing::line(Some(&conn), 10).unwrap();
    assert!(
        alone.contains("\"11 ") && alone.contains("and 11 older"),
        "{alone}"
    );
}

#[test]
fn every_request_is_in_the_opening_state_and_a_long_list_ends_it() {
    let _shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    super::tests::say(&mut conn, 1, json!({"message": "talk"}), noon());
    let lines = |conn: &Connection| super::facts::state_lines(conn, None, None, None, noon(), None);
    standing::add(&conn, None, "short answers", false, false, noon()).unwrap();
    assert!(lines(&conn)[0].ends_with("end them: s1 \"short answers\"."));
    for n in 0..standing::AT_MOST as i64 {
        let words = format!("{n:02} {}", "word ".repeat(59));
        standing::add(&conn, None, words.trim(), true, false, noon() + 1 + n).unwrap();
    }
    let state = lines(&conn);
    assert!(
        state[0].len() <= standing::MESSAGE_BYTES + 100,
        "{}",
        state[0].len()
    );
    assert!(state[0].contains("\"11 ") && state[0].ends_with("older, further down."));
    let whole = state.join("\n");
    for id in (1..=12)
        .map(|n| format!("e{n} \""))
        .chain(["s1 \"".to_owned()])
    {
        assert_eq!(whole.matches(&id).count(), 1, "{id}");
    }
    assert_eq!(state.last().unwrap(), "- s1 \"short answers\"");
}
#[test]
fn of_requests_made_in_one_message_the_last_is_the_newest() {
    let _shared = Shared::new();
    let conn = store::in_memory().unwrap();
    for n in 0..3 {
        standing::add(&conn, None, &format!("wish {n}"), false, false, noon()).unwrap();
    }
    let line = standing::line(Some(&conn), standing::MESSAGE_BYTES).unwrap();
    assert!(line.find("wish 2") < line.find("wish 0"), "{line}");
}

#[test]
fn a_long_list_still_fits_a_message_and_says_what_it_left_out() {
    let _shared = Shared::new();
    let conn = store::in_memory().unwrap();
    for n in 0..10 {
        let words = format!("wish {n} {}", "word ".repeat(40));
        standing::add(&conn, None, &words, false, false, noon() + n).unwrap();
    }
    let line = standing::line(Some(&conn), standing::MESSAGE_BYTES).unwrap();
    assert!(line.len() <= standing::MESSAGE_BYTES, "{}", line.len());
    assert!(line.contains("wish 9") && line.contains("older, listed when"));
    assert!(
        standing::line(Some(&conn), usize::MAX)
            .unwrap()
            .contains("wish 0")
    );
}

#[test]
fn a_wish_for_no_review_checks_keeps_its_flag_and_the_same_words_can_gain_it() {
    let _shared = Shared::new();
    let mut conn = store::in_memory().unwrap();
    let wish = "stop all review checks";
    said(&mut conn, 1, json!({"words": wish}), wish);
    assert!(!standing::no_checks(&conn));
    let kept = said(
        &mut conn,
        2,
        json!({"words": wish, "no_checks": true}),
        wish,
    );
    assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
    assert!(standing::no_checks(&conn));
    assert_eq!(words(&conn), [("s2".to_owned(), wish.to_owned())]);
    said(&mut conn, 3, json!({"words": wish}), wish);
    assert_eq!(words(&conn), [("s2".to_owned(), wish.to_owned())]);
    let moved = |conn: &Connection, id: &str, every: bool| {
        let (wish, ending) = standing::rescope(conn, id, every, noon()).unwrap();
        ending.finish(noon()).unwrap();
        wish.id
    };
    assert_eq!(moved(&conn, "s2", true), "e1");
    assert!(standing::no_checks(&conn));
    standing::end(&conn, "e1", noon())
        .unwrap()
        .1
        .finish(noon())
        .unwrap();
    assert!(!standing::no_checks(&conn));
    standing::add(&conn, None, wish, true, false, noon()).unwrap();
    standing::add(&conn, None, wish, true, true, noon()).unwrap();
    assert_eq!(words(&conn), [("e3".to_owned(), wish.to_owned())]);
    assert!(standing::no_checks(&conn));
}
