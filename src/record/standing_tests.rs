use rusqlite::Connection;
use serde_json::{Value, json};

use super::standing::{self, share_in};
use super::store;
use super::tests::{DAY, noon};
use super::turn::{self, Committed, Row, TurnRequest};

struct Shared(std::path::PathBuf);

impl Shared {
    fn new() -> Self {
        let name = crate::learner::store::new_id("standing").unwrap();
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
                "show full steps, never say simplifying gives".to_owned()
            ),
            ("e1".to_owned(), "I program, use code examples".to_owned()),
        ]
    );
    let facts = super::facts::turn_facts(&conn, None, "claude:other", noon() + 40 * DAY, false);
    assert_eq!(facts[0].0, "standing requests");
    assert!(
        facts[0].1.contains("never say simplifying gives")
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
fn the_same_wish_is_kept_once_and_its_scope_can_change() {
    let _shared = Shared::new();
    let conn = store::in_memory().unwrap();
    let first = standing::add(&conn, None, "Use  my notation", false, noon()).unwrap();
    let again = standing::add(&conn, None, "use my notation", false, noon() + 1).unwrap();
    assert_eq!(first.id, again.id);
    let moved = standing::rescope(&conn, "s1", true, noon() + 2).unwrap();
    assert_eq!((moved.id.as_str(), moved.every_course), ("e1", true));
    assert_eq!(words(&conn).len(), 1);
    let back = standing::rescope(&conn, "e1", false, noon() + 3).unwrap();
    assert_eq!(back.id, "s2");
    assert!(standing::end(&conn, "e1", noon() + 4).is_err());
    assert!(standing::end(&conn, "nothing", noon() + 4).is_err());
    assert!(standing::add(&conn, None, "   ", false, noon()).is_err());
    assert!(standing::add(&conn, None, &"x".repeat(400), false, noon()).is_err());
    for n in 0..standing::AT_MOST - 1 {
        standing::add(&conn, None, &format!("wish {n}"), false, noon()).unwrap();
    }
    assert!(standing::add(&conn, None, "one too many", false, noon()).is_err());
}

#[test]
fn what_holds_for_every_course_is_read_in_another_course_and_only_grows() {
    let shared = Shared::new();
    let here = store::in_memory().unwrap();
    let there = store::in_memory().unwrap();
    standing::add(&here, None, "code examples", true, noon()).unwrap();
    standing::add(&here, None, "only here", false, noon()).unwrap();
    assert_eq!(
        words(&there),
        [("e1".to_owned(), "code examples".to_owned())]
    );
    let before = std::fs::read_to_string(shared.file()).unwrap();
    standing::end(&there, "e1", noon()).unwrap();
    let after = std::fs::read_to_string(shared.file()).unwrap();
    assert!(after.starts_with(&before) && after.len() > before.len());
    assert!(words(&there).is_empty());
    standing::add(&there, None, "short answers", true, noon()).unwrap();
    assert_eq!(words(&here)[1].0, "e2", "a number is never used twice");
}

#[cfg(unix)]
#[test]
fn the_file_for_every_course_is_private_and_a_link_in_its_place_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let shared = Shared::new();
    let conn = store::in_memory().unwrap();
    standing::add(&conn, None, "code examples", true, noon()).unwrap();
    let mode = std::fs::metadata(shared.file())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let elsewhere = shared.0.join("elsewhere.jsonl");
    std::fs::rename(shared.file(), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, shared.file()).unwrap();
    let before = std::fs::read_to_string(&elsewhere).unwrap();
    assert!(standing::add(&conn, None, "through a link", true, noon()).is_err());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), before);
    assert!(words(&conn).is_empty(), "nothing is read through a link");
}

#[test]
fn a_long_list_still_fits_a_message_and_says_what_it_left_out() {
    let _shared = Shared::new();
    let conn = store::in_memory().unwrap();
    for n in 0..10 {
        let words = format!("wish {n} {}", "word ".repeat(40));
        standing::add(&conn, None, &words, false, noon() + n).unwrap();
    }
    let line = standing::line(Some(&conn), Some(standing::MESSAGE_BYTES)).unwrap();
    assert!(line.len() < standing::MESSAGE_BYTES + 200, "{}", line.len());
    assert!(line.contains("wish 9") && line.contains("older, listed when"));
    assert!(
        standing::line(Some(&conn), None)
            .unwrap()
            .contains("wish 0")
    );
}
