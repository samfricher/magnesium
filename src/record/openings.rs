use std::collections::BTreeSet;

use rusqlite::{Connection, params};

use super::book;
use super::store::Done;
use super::turn::{Posed, part_of};
use crate::sql::{Sql, rows_of};

rows_of! {
    struct Candidate {
        opening: i64,
        reference: String,
        turn: i64,
        thread: String,
        shared: bool,
        asked: bool,
    }
}

pub(super) fn link(tx: &Connection, turn_no: i64, task: Option<i64>, now_ms: i64) -> Done {
    let since = book::sitting_start(&book::turns(tx, now_ms)?, now_ms);
    let asking = tx.rows::<(i64, String, i64, String, Posed)>(
        "SELECT task_no, ref, turn_no, thread, posed FROM tasks
          WHERE turn_no = ?1 OR task_no = ?2 ORDER BY task_no = ?2, task_no",
        params![turn_no, task],
    )?;
    for (task_no, reference, set_in, thread, posed) in asking {
        let candidates = tx.rows::<Candidate>(
            "SELECT o.opening_no AS opening, o.ref AS reference, o.turn_no AS turn, w.thread,
                    EXISTS(SELECT 1 FROM json_each(o.items_json) i JOIN task_items t ON t.item = i.value
                            WHERE t.task_no = ?1) AS shared,
                    EXISTS(SELECT 1 FROM tasks b WHERE b.task_no < ?1 AND b.turn_no >= o.turn_no
                              AND (b.ref = o.ref COLLATE NOCASE OR b.ref = ?2 COLLATE NOCASE)) AS asked
               FROM openings o JOIN turns w ON w.turn_no = o.turn_no
              WHERE o.turn_no <= ?3 AND o.at_ms >= ?4
              ORDER BY o.turn_no = ?5 DESC, w.thread = ?6 DESC, o.opening_no DESC",
            params![task_no, reference, turn_no, since, set_in, thread],
        )?;
        let whole = reference.trim().to_lowercase();
        let name = |one: &Candidate| one.reference.trim().to_lowercase();
        let its_own = |one: &Candidate| one.turn == set_in && name(one) == whole;
        let paper = !candidates.iter().any(its_own);
        let mut taken = BTreeSet::new();
        for one in &candidates {
            let again = || posed != Posed::NewSetting && one.thread == thread;
            let asks = (paper && one.turn == set_in)
                || (part_of(&whole, &name(one)) && one.shared && (!one.asked || again()));
            if asks && taken.insert(name(one)) {
                tx.execute(
                    "INSERT OR IGNORE INTO task_openings(task_no, opening_no) VALUES(?1, ?2)",
                    params![task_no, one.opening],
                )?;
            }
        }
    }
    Ok(())
}
