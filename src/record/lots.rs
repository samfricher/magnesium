use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::store::fail;
use super::{schedule, standing, untried};
use crate::course_map::{RecordTarget, RecordView};
use crate::study_day::{Rollover, StudyDay};

pub(crate) const TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS lots(
  lot_no INTEGER PRIMARY KEY,
  target TEXT NOT NULL,
  day TEXT NOT NULL,
  nth INTEGER NOT NULL CHECK (nth >= 1),
  item TEXT NOT NULL,
  chance REAL NOT NULL CHECK (chance > 0 AND chance <= 1),
  claimed REAL,
  frame TEXT NOT NULL CHECK (json_valid(frame)),
  build TEXT NOT NULL,
  drawn_ms INTEGER NOT NULL,
  UNIQUE(target, day, nth)
) STRICT;
CREATE TRIGGER IF NOT EXISTS lots_kept BEFORE DELETE ON lots
BEGIN SELECT RAISE(ABORT, 'the record keeps every lot drawn'); END;
CREATE TRIGGER IF NOT EXISTS lots_drawn_once BEFORE UPDATE ON lots
BEGIN SELECT RAISE(ABORT, 'a lot is drawn once'); END;
CREATE TABLE IF NOT EXISTS test_marks(
  mark_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  target TEXT NOT NULL,
  got REAL NOT NULL CHECK (got >= 0),
  out_of REAL NOT NULL CHECK (out_of > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS test_marks_kept BEFORE DELETE ON test_marks
BEGIN SELECT RAISE(ABORT, 'the record keeps every test mark'); END;
CREATE TRIGGER IF NOT EXISTS test_marks_written_once BEFORE UPDATE ON test_marks
BEGIN SELECT RAISE(ABORT, 'a test mark is written once; a later one stands'); END;
INSERT OR IGNORE INTO meta(key, value) VALUES('lot_seed', lower(hex(randomblob(16))));
"#;

const A_SHORT_DAY: i64 = 60;
const A_LONG_DAY: i64 = 180;
const MARK_ASKED_WITHIN_DAYS: i64 = 45;

const MET: &str = "met";
const NEVER: &str = "never";
const CUT: &str = "cut";
const TODAY: &str = "today";

struct Leaf {
    item: String,
    topic: String,
    weight: f64,
    state: &'static str,
}

struct Frame {
    leaves: Vec<Leaf>,
    bare: f64,
}

fn build() -> String {
    match option_env!("MAGNESIUM_BUILD_COMMIT").filter(|commit| !commit.is_empty()) {
        Some(commit) => format!("{}+{commit}", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_owned(),
    }
}

fn known(conn: &Connection, view: &RecordView, now_ms: i64) -> BTreeSet<String> {
    let mut items: BTreeSet<String> = untried::tried(Some(conn), view, now_ms)
        .into_keys()
        .collect();
    items.extend(shown(conn, 0, now_ms));
    items
}

fn shown(conn: &Connection, since: i64, now_ms: i64) -> BTreeSet<String> {
    let moves = super::state::Moves::load(conn);
    conn.prepare(
        "SELECT x.item FROM touches x JOIN turns t ON t.turn_no = x.turn_no
          WHERE t.at_ms >= ?1 AND t.at_ms <= ?2",
    )
    .and_then(|mut statement| {
        statement
            .query_map([since, now_ms], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()
    })
    .unwrap_or_default()
    .iter()
    .map(|item| moves.home(item))
    .collect()
}

fn answered(conn: &Connection, since: i64, now_ms: i64) -> BTreeSet<String> {
    let moves = super::state::Moves::load(conn);
    conn.prepare(
        "SELECT i.item FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          WHERE a.at_ms >= ?1 AND a.at_ms <= ?2",
    )
    .and_then(|mut statement| {
        statement
            .query_map([since, now_ms], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()
    })
    .unwrap_or_default()
    .iter()
    .map(|item| moves.home(item))
    .collect()
}

fn day_starts(now_ms: i64) -> i64 {
    StudyDay::at(now_ms)
        .begins_ms(Rollover::current())
        .unwrap_or(now_ms)
}

fn worked_today(conn: &Connection, now_ms: i64) -> BTreeSet<String> {
    let since = day_starts(now_ms);
    let mut items = shown(conn, since, now_ms);
    items.extend(answered(conn, since, now_ms));
    items
}

fn touches(view: &RecordView, items: &BTreeSet<String>, leaf: &str) -> bool {
    items.contains(leaf)
        || untried::idea_of(view, leaf).is_some_and(|idea| items.contains(&idea))
        || untried::asks_what_it_uses(view.item_kinds.get(leaf).map_or("", String::as_str))
            && view
                .uses
                .get(leaf)
                .is_some_and(|used| !used.is_empty() && used.iter().all(|one| items.contains(one)))
}

fn cut_ideas(view: &RecordView, target: &RecordTarget, asked: &[String]) -> Vec<String> {
    let kind = |item: &str| view.item_kinds.get(item).map_or("", String::as_str);
    let cut = |kinds: &[&str]| -> Vec<String> {
        target
            .cut
            .iter()
            .filter(|item| kinds.contains(&kind(item)) && target.topics.contains_key(*item))
            .filter(|item| !asked.contains(item))
            .cloned()
            .collect()
    };
    let mut found = cut(&["form", "bridge"]);
    let whole: BTreeSet<String> = asked
        .iter()
        .chain(&found)
        .filter_map(|item| untried::idea_of(view, item))
        .collect();
    found.extend(
        cut(&["idea", "foundation"])
            .into_iter()
            .filter(|idea| !whole.contains(idea)),
    );
    found
}

fn asked_by_papers(view: &RecordView) -> BTreeMap<String, usize> {
    let mut asked = BTreeMap::new();
    for (question, used) in &view.uses {
        if view
            .item_kinds
            .get(question)
            .is_some_and(|kind| kind == "question")
        {
            for item in used {
                *asked.entry(item.clone()).or_insert(0) += 1;
            }
        }
    }
    asked
}

fn frame(conn: &Connection, view: &RecordView, target: &RecordTarget, now_ms: i64) -> Frame {
    let every = untried::leaves(view, &target.slug, &|_| true);
    let kept = schedule::askable_now(Some(conn), view, target, now_ms);
    let known = known(conn, view, now_ms);
    let today = worked_today(conn, now_ms);
    let topic_of = |item: &str| {
        target
            .topics
            .get(item)
            .cloned()
            .unwrap_or_else(|| item.to_owned())
    };
    let shared = target.shares.values().any(|share| *share > 0.0);
    let by_topic: BTreeMap<&str, f64> = target
        .topics
        .iter()
        .filter_map(|(item, topic)| Some((topic.as_str(), *target.shares.get(item)?)))
        .collect();
    let asked = asked_by_papers(view);
    let pull = |item: &str| {
        let direct = asked.get(item).copied().unwrap_or(0);
        let idea = untried::idea_of(view, item).and_then(|idea| asked.get(&idea).copied());
        1.0 + (direct + idea.unwrap_or(0)) as f64
    };
    let mut items = every.items().to_vec();
    items.extend(cut_ideas(view, target, &items));
    let mut inside: BTreeMap<String, f64> = BTreeMap::new();
    for item in &items {
        *inside.entry(topic_of(item)).or_insert(0.0) += pull(item);
    }
    let share = |topic: &str| match (shared, by_topic.get(topic).or(target.shares.get(topic))) {
        (true, share) => share.copied().unwrap_or(0.0).max(0.0),
        (false, _) => 1.0,
    };
    let all: f64 = target
        .topics
        .values()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|topic| share(topic))
        .sum();
    let held: f64 = inside.keys().map(|topic| share(topic)).sum();
    let mut leaves: Vec<Leaf> = items
        .iter()
        .map(|item| {
            let topic = topic_of(item);
            Leaf {
                weight: if held > 0.0 {
                    share(&topic) / held * pull(item) / inside[&topic]
                } else {
                    0.0
                },
                state: if !kept.has(item) {
                    CUT
                } else if touches(view, &today, item) {
                    TODAY
                } else if touches(view, &known, item) {
                    MET
                } else {
                    NEVER
                },
                item: item.clone(),
                topic,
            }
        })
        .filter(|leaf| leaf.weight > 0.0)
        .collect();
    leaves.sort_by(|a, b| a.item.cmp(&b.item));
    Frame {
        leaves,
        bare: if all > held { (all - held) / all } else { 0.0 },
    }
}

impl Frame {
    fn to_json(&self) -> Value {
        json!({
            "bare": self.bare,
            "leaves": self.leaves.iter().map(|leaf| json!([leaf.item, leaf.topic, leaf.weight, leaf.state])).collect::<Vec<_>>(),
        })
    }

    fn draw(&self, taken: &[String], unit: f64) -> Option<(&Leaf, f64)> {
        let open: Vec<&Leaf> = self
            .leaves
            .iter()
            .filter(|leaf| leaf.state == MET && !taken.contains(&leaf.item))
            .collect();
        let total: f64 = open.iter().map(|leaf| leaf.weight).sum();
        let mut left = unit * total;
        let mut last = None;
        for leaf in open {
            last = Some((leaf, leaf.weight / total));
            left -= leaf.weight;
            if left < 0.0 {
                break;
            }
        }
        last
    }
}

pub(crate) fn unit(seed: &str, target: &str, day: &str, nth: usize, opened_ms: i64) -> f64 {
    let digest = Sha256::digest(format!("{seed}\n{target}\n{day}\n{nth}\n{opened_ms}").as_bytes());
    let mut first = [0_u8; 8];
    first.copy_from_slice(&digest[..8]);
    (u64::from_be_bytes(first) >> 11) as f64 / (1_u64 << 53) as f64
}

fn found<'a>(
    view: Option<&'a RecordView>,
    target: Option<&str>,
) -> Option<(&'a RecordView, &'a RecordTarget)> {
    let view = view?;
    let slug = target?;
    let target = view.targets.iter().find(|one| one.slug == slug)?;
    Some((view, target))
}

pub(crate) fn begin_day(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    ask_for_a_mark(conn, view, now_ms)?;
    let Some((view, target)) = found(view, target) else {
        return Ok(());
    };
    let today = crate::sittings::local_day(now_ms);
    let test = schedule::test_day(Some(target), now_ms);
    if standing::no_checks(conn) || test == Some(today) || (target.at.is_some() && test.is_none()) {
        return Ok(());
    }
    let day = today.to_string();
    let drawn: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM lots WHERE target = ?1 AND day = ?2)",
            [&target.slug, &day],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if drawn {
        return Ok(());
    }
    let frame = frame(conn, view, target, now_ms);
    if frame.leaves.iter().all(|leaf| leaf.state != MET) {
        return Ok(());
    }
    let seed: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'lot_seed'", [], |r| {
            r.get(0)
        })
        .map_err(fail)?;
    let since = super::facts::sitting_start(conn, now_ms);
    let schedule = schedule::compute_in(conn, Some(view), Some(target), since, now_ms);
    let count = match schedule.sitting(Some(target), false).minutes {
        minutes if minutes < A_SHORT_DAY => 1,
        minutes if minutes < A_LONG_DAY => 2,
        _ => 3,
    };
    let words = frame.to_json().to_string();
    let tx = conn.unchecked_transaction().map_err(fail)?;
    let mut taken = Vec::new();
    for nth in 1..=count {
        let Some((leaf, chance)) = frame.draw(&taken, unit(&seed, &target.slug, &day, nth, now_ms))
        else {
            break;
        };
        tx.execute(
            "INSERT OR IGNORE INTO lots(target, day, nth, item, chance, claimed, frame, build, drawn_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                target.slug,
                day,
                nth as i64,
                leaf.item,
                chance.min(1.0),
                schedule.recall_today(&leaf.item),
                words,
                build(),
                now_ms
            ],
        )
        .map_err(fail)?;
        taken.push(leaf.item.clone());
    }
    tx.commit().map_err(fail)
}

fn waiting(
    conn: &Connection,
    view: &RecordView,
    target: &RecordTarget,
    now_ms: i64,
) -> Option<String> {
    let day = crate::sittings::local_day(now_ms).to_string();
    let lots: Vec<(String, bool)> = conn
        .prepare(
            "SELECT l.item, EXISTS(
                SELECT 1 FROM task_items i JOIN tasks k ON k.task_no = i.task_no
                  JOIN turns t ON t.turn_no = k.turn_no
                 WHERE i.item = l.item AND t.at_ms >= l.drawn_ms)
               FROM lots l WHERE l.target = ?1 AND l.day = ?2 ORDER BY l.nth",
        )
        .and_then(|mut statement| {
            statement
                .query_map([&target.slug, &day], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .ok()?;
    let today = worked_today(conn, now_ms);
    lots.into_iter()
        .find(|(item, posed)| {
            !posed && !touches(view, &today, item) && view.items.contains_key(item)
        })
        .map(|(item, _)| item)
}

pub(crate) fn fact(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Option<String> {
    let (view, target) = found(view, target)?;
    if standing::no_checks(conn) {
        return None;
    }
    let item = waiting(conn, view, target, now_ms)?;
    let title: String = untried::full_title(view, &item).chars().take(90).collect();
    Some(format!(
        " Drawn by lot to see what has stayed: {item} ({title}). Set it before anything new, unless they ask for something else: one whole question at the level of the real test, in a case they have not met, with {item} in the task's items. Teach, hint and warn of nothing first."
    ))
}

fn ask_for_a_mark(conn: &Connection, view: Option<&RecordView>, now_ms: i64) -> Result<(), String> {
    let today = crate::sittings::local_day(now_ms);
    for target in view.map(|view| view.targets.as_slice()).unwrap_or_default() {
        let Some(day) = target.at.as_deref().and_then(schedule::day_of) else {
            continue;
        };
        let since = (today - day).num_days();
        if !(1..=MARK_ASKED_WITHIN_DAYS).contains(&since) {
            continue;
        }
        conn.execute(
            "INSERT OR IGNORE INTO meta(key, value)
             SELECT 'mark_asked:' || ?1, ?2
              WHERE EXISTS(SELECT 1 FROM turns WHERE target = ?1)
                AND NOT EXISTS(SELECT 1 FROM test_marks WHERE target = ?1)",
            params![target.slug, now_ms.to_string()],
        )
        .map_err(fail)?;
    }
    Ok(())
}

pub(crate) fn mark_fact(
    conn: &Connection,
    view: Option<&RecordView>,
    now_ms: i64,
) -> Option<String> {
    let target = view?.targets.iter().find(|target| {
        conn.query_row(
            "SELECT value FROM meta WHERE key = 'mark_asked:' || ?1",
            [&target.slug],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .is_some_and(|asked| asked == now_ms.to_string())
    })?;
    Some(format!(
        " {} is over and has no mark on the record. Say once, in one sentence, that they can give you the mark when it is back; when they do, send test_mark \"{} 31/40\" with their mark.",
        target.label, target.slug
    ))
}

pub(crate) struct Mark {
    pub(crate) target: Option<String>,
    pub(crate) got: f64,
    pub(crate) out_of: f64,
}

impl Mark {
    pub(crate) fn read(said: &str) -> Result<Mark, String> {
        let (target, mark) = match said.trim().rsplit_once(char::is_whitespace) {
            Some((slug, mark)) => (Some(slug.trim().to_owned()), mark),
            None => (None, said.trim()),
        };
        let parts = match mark.strip_suffix('%') {
            Some(share) => share.parse().ok().map(|got: f64| (got, 100.0)),
            None => mark
                .split_once('/')
                .and_then(|(got, out_of)| Some((got.parse().ok()?, out_of.parse::<f64>().ok()?))),
        };
        parts
            .filter(|(got, out_of): &(f64, f64)| {
                out_of.is_finite() && *out_of > 0.0 && (0.0..=2.0 * out_of).contains(got)
            })
            .map(|(got, out_of)| Mark { target, got, out_of })
            .ok_or_else(|| {
                format!("turn: test_mark is the test's slug and the whole mark, such as \"midterm 31/40\", not \"{said}\"")
            })
    }
}

pub(crate) fn keep_mark(
    conn: &Connection,
    turn_no: i64,
    target: Option<&str>,
    said: &str,
    now_ms: i64,
) -> Result<(), String> {
    let mark = Mark::read(said)?;
    let target = mark
        .target
        .as_deref()
        .or(target)
        .ok_or("turn: test_mark names no test: put its slug first")?;
    conn.execute(
        "INSERT INTO test_marks(turn_no, target, got, out_of, at_ms) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![turn_no, target, mark.got, mark.out_of, now_ms],
    )
    .map_err(fail)?;
    Ok(())
}
