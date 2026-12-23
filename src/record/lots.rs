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
  title TEXT NOT NULL,
  question TEXT,
  question_title TEXT,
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

const MINUTES_FOR_EACH: i64 = 30;
const MOST_A_DAY: i64 = 6;
const MARK_ASKED_WITHIN_DAYS: i64 = 45;
const WARM_MS: i64 = 6 * 60 * 60 * 1000;
const MOST_NAMED: i64 = 3;
const FROM_PAPERS: f64 = 0.75;
const ASKED_BY_ONE: f64 = 0.25;

const MET: &str = "met";
const NEVER: &str = "never";
const CUT: &str = "cut";
const TODAY: &str = "today";

struct Leaf {
    item: String,
    topic: String,
    weight: f64,
    state: &'static str,
    idea: Option<String>,
    under: Option<String>,
    questions: Vec<String>,
}

impl Leaf {
    fn whole(&self) -> &str {
        self.idea.as_deref().unwrap_or(&self.item)
    }
}

struct Frame {
    test_at: Option<String>,
    leaves: Vec<Leaf>,
    noted: BTreeMap<String, Value>,
    names: BTreeMap<String, String>,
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

fn today_from(now_ms: i64) -> i64 {
    day_starts(now_ms).min(now_ms - WARM_MS)
}

fn worked_today(conn: &Connection, view: &RecordView, now_ms: i64) -> BTreeSet<String> {
    let since = today_from(now_ms);
    let mut items = shown(conn, since, now_ms);
    items.extend(answered(conn, since, now_ms));
    let none = untried::Tried::new();
    items.extend(untried::tried_since(Some(conn), view, since, now_ms, none).into_keys());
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

fn warmed(view: &RecordView, today: &BTreeSet<String>, leaf: &str) -> bool {
    touches(view, today, leaf)
        || untried::idea_of(view, leaf).is_some_and(|idea| {
            today
                .iter()
                .any(|item| untried::idea_of(view, item).as_ref() == Some(&idea))
        })
}

fn cut_ideas(view: &RecordView, target: &RecordTarget, asked: &[String]) -> Vec<String> {
    let kind = |item: &str| view.item_kinds.get(item).map_or("", String::as_str);
    let cut = |kinds: &[&str]| -> Vec<String> {
        target
            .cut
            .iter()
            .filter(|item| kinds.contains(&kind(item)))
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

fn asked_by_papers(view: &RecordView) -> BTreeMap<&str, Vec<&str>> {
    let real = |question: &str| {
        view.item_kinds
            .get(question)
            .is_some_and(|k| k == "question")
    };
    let with_marks: BTreeSet<&str> = view
        .uses
        .iter()
        .filter(|(question, used)| {
            !used.is_empty() && real(question) && view.marked.contains(question.as_str())
        })
        .map(|(question, _)| paper_of(view, question))
        .collect();
    let mut asked: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let counts = |question: &str| {
        real(question) && (with_marks.is_empty() || with_marks.contains(paper_of(view, question)))
    };
    for question in view.item_kinds.keys().filter(|item| counts(item)) {
        asked.entry(question).or_default().push(question);
    }
    for (question, used) in &view.uses {
        if counts(question) {
            for item in used {
                asked.entry(item).or_default().push(question);
            }
        }
    }
    asked
}

fn paper_of<'a>(view: &'a RecordView, question: &'a str) -> &'a str {
    let place = view.places.get(question);
    place.and_then(|p| p.file.as_deref()).unwrap_or(question)
}

fn as_noted(view: &RecordView, question: &str) -> Value {
    let place = view.places.get(question);
    json!({
        "title": untried::full_title(view, question),
        "file": place.and_then(|place| place.file.as_deref()),
        "sha": place.and_then(|place| place.sha.as_deref()?.get(..16)),
        "ref": place.and_then(|place| place.reference.as_deref()),
        "at": place.and_then(|place| place.start),
    })
}

fn asked_again(view: &RecordView, questions: &[&str]) -> f64 {
    let papers: BTreeSet<&str> = questions
        .iter()
        .map(|question| paper_of(view, question))
        .collect();
    let each = if papers.len() > 1 { 1.0 } else { ASKED_BY_ONE };
    questions.len() as f64 * each
}

fn frame(conn: &Connection, view: &RecordView, target: &RecordTarget, now_ms: i64) -> Frame {
    let every = untried::leaves(view, &target.slug, &|_| true);
    let kept = schedule::askable_now(Some(conn), view, target, now_ms);
    let known = known(conn, view, today_from(now_ms) - 1);
    let today = worked_today(conn, view, now_ms);
    let topic_of = |item: &str| {
        target
            .topics
            .get(item)
            .cloned()
            .unwrap_or_else(|| item.to_owned())
    };
    let by_topic: BTreeMap<&str, f64> = target
        .topics
        .iter()
        .filter_map(|(item, topic)| Some((topic.as_str(), *target.shares.get(item)?)))
        .filter(|(_, share)| *share > 0.0)
        .collect();
    let average = match by_topic.len() {
        0 => 1.0,
        n => by_topic.values().sum::<f64>() / n as f64,
    };
    let share = |topic: &str| match by_topic.get(topic) {
        Some(share) => *share,
        None if target.topics.contains_key(topic) && !by_topic.is_empty() => 0.0,
        None => average,
    };
    let asked = asked_by_papers(view);
    let listed = |item: &str| {
        let of = |one: &str| {
            let some = asked.get(one).filter(|some| !some.is_empty())?;
            Some((one.to_owned(), some.clone()))
        };
        of(item).or_else(|| of(&untried::idea_of(view, item)?))
    };
    let questions = |item: &str| listed(item).map(|(_, some)| some).unwrap_or_default();
    let mut items = every.items().to_vec();
    items.extend(cut_ideas(view, target, &items));
    let mut inside: BTreeMap<String, usize> = BTreeMap::new();
    for item in &items {
        *inside.entry(topic_of(item)).or_insert(0) += 1;
    }
    let held: f64 = inside.keys().map(|topic| share(topic)).sum();
    let pull = |item: &str| {
        if share(&topic_of(item)) > 0.0 {
            asked_again(view, &questions(item))
        } else {
            0.0
        }
    };
    let pulled: f64 = items.iter().map(|item| pull(item)).sum();
    let from_papers = if pulled > 0.0 { FROM_PAPERS } else { 0.0 };
    let mut leaves: Vec<Leaf> = items
        .iter()
        .map(|item| {
            let topic = topic_of(item);
            Leaf {
                weight: if held > 0.0 {
                    let by_plan = share(&topic) / held / inside[&topic] as f64;
                    let by_papers = pull(item) / pulled.max(f64::MIN_POSITIVE);
                    (1.0 - from_papers) * by_plan + from_papers * by_papers
                } else {
                    0.0
                },
                state: if !kept.has(item) {
                    CUT
                } else if warmed(view, &today, item) {
                    TODAY
                } else if touches(view, &known, item) {
                    MET
                } else {
                    NEVER
                },
                item: item.clone(),
                topic,
                idea: untried::idea_of(view, item),
                under: listed(item).map(|(under, _)| under),
                questions: questions(item).into_iter().map(str::to_owned).collect(),
            }
        })
        .filter(|leaf| leaf.weight > 0.0)
        .collect();
    leaves.sort_by(|a, b| a.item.cmp(&b.item));
    let noted = leaves
        .iter()
        .flat_map(|leaf| &leaf.questions)
        .map(|question| (question.clone(), as_noted(view, question)))
        .collect();
    let names = leaves
        .iter()
        .filter_map(|leaf| leaf.under.as_ref())
        .map(|under| (under.clone(), untried::full_title(view, under)))
        .collect();
    Frame {
        test_at: target.at.clone(),
        leaves,
        noted,
        names,
    }
}

impl Frame {
    fn words(&self) -> String {
        json!({
            "test_at": self.test_at,
            "noted": self.noted,
            "names": self.names,
            "leaves": self.leaves.iter().map(|leaf| json!({
                "item": leaf.item, "idea": leaf.idea, "topic": leaf.topic, "weight": leaf.weight, "state": leaf.state, "under": leaf.under, "questions": leaf.questions,
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }

    fn draw(&self, taken: &[&Leaf], unit: f64) -> Option<(&Leaf, f64)> {
        let open: Vec<&Leaf> = self
            .leaves
            .iter()
            .filter(|leaf| {
                leaf.state == MET && !taken.iter().any(|one| one.whole() == leaf.whole())
            })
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

pub(crate) struct Hat<'a> {
    pub(crate) seed: &'a str,
    pub(crate) target: &'a str,
    pub(crate) day: &'a str,
    pub(crate) opened_ms: i64,
    pub(crate) frame: &'a str,
}

impl Hat<'_> {
    pub(crate) fn unit(&self, what: &str) -> f64 {
        let Hat {
            seed,
            target,
            day,
            opened_ms,
            frame,
        } = self;
        let digest = Sha256::digest(
            format!("{seed}\n{target}\n{day}\n{what}\n{opened_ms}\n{frame}").as_bytes(),
        );
        let mut first = [0_u8; 8];
        first.copy_from_slice(&digest[..8]);
        (u64::from_be_bytes(first) >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn over(target: &RecordTarget, now_ms: i64) -> bool {
    target.at.is_some() && schedule::test_day(Some(target), now_ms).is_none()
}

fn found<'a>(
    conn: &Connection,
    view: Option<&'a RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Option<(&'a RecordView, &'a RecordTarget)> {
    let view = view?;
    let named = |slug: &str| view.targets.iter().find(|one| one.slug == slug);
    let own = named(target?)?;
    let next = over(own, now_ms)
        .then(|| schedule::current_target(conn, Some(view), None, now_ms))
        .flatten();
    Some((view, next.as_deref().and_then(named).unwrap_or(own)))
}

pub(crate) fn begin_day(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Result<(), String> {
    ask_for_a_mark(conn, view, now_ms)?;
    conn.execute(
        "INSERT OR IGNORE INTO meta(key, value) VALUES('lots_from', ?1)",
        [now_ms.to_string()],
    )
    .map_err(fail)?;
    let Some((view, target)) = found(conn, view, target, now_ms) else {
        return Ok(());
    };
    let today = crate::sittings::local_day(now_ms);
    let test = schedule::test_day(Some(target), now_ms);
    if standing::no_checks(conn) || test == Some(today) || over(target, now_ms) {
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
    let minutes = schedule.sitting(Some(target), false).minutes;
    let count = (minutes / MINUTES_FOR_EACH).clamp(1, MOST_A_DAY);
    let words = frame.words();
    let hat = Hat {
        seed: &seed,
        target: &target.slug,
        day: &day,
        opened_ms: now_ms,
        frame: &words,
    };
    let tx = conn.unchecked_transaction().map_err(fail)?;
    let mut taken: Vec<&Leaf> = Vec::new();
    for nth in 1..=count {
        let Some((leaf, chance)) = frame.draw(&taken, hat.unit(&nth.to_string())) else {
            break;
        };
        let among = leaf.questions.len();
        let pick = (hat.unit(&format!("{nth} question")) * among as f64) as usize;
        let question = leaf.questions.get(pick);
        tx.execute(
            "INSERT OR IGNORE INTO lots(target, day, nth, item, title, question, question_title, chance, claimed, frame, build, drawn_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                target.slug,
                day,
                nth,
                leaf.item,
                untried::full_title(view, &leaf.item),
                question,
                question.map(|question| untried::full_title(view, question)),
                chance.min(1.0),
                schedule.recall_today(&leaf.item),
                words,
                build(),
                now_ms
            ],
        )
        .map_err(fail)?;
        taken.push(leaf);
    }
    tx.commit().map_err(fail)
}

fn waiting(
    conn: &Connection,
    view: &RecordView,
    target: &RecordTarget,
    now_ms: i64,
) -> Option<(String, Option<String>)> {
    let day = crate::sittings::local_day(now_ms).to_string();
    let lots: Vec<(String, Option<String>, i64)> = conn
        .prepare(
            "SELECT item, question, drawn_ms FROM lots WHERE target = ?1 AND day = ?2 ORDER BY nth",
        )
        .and_then(|mut statement| {
            statement
                .query_map([&target.slug, &day], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect()
        })
        .ok()?;
    let moves = super::state::Moves::load(conn);
    let posed = posed_since(conn, lots.first()?.2, &moves).ok()?;
    let today = worked_today(conn, view, now_ms);
    let kept = schedule::askable_now(Some(conn), view, target, now_ms);
    let since = super::facts::sitting_start(conn, now_ms).min(day_starts(now_ms));
    let chosen = schedule::choices(conn, &moves, Some(&target.slug), now_ms);
    let put_off = |item: &str| {
        chosen
            .get(item)
            .is_some_and(|(choice, at)| choice == "set_aside" && *at >= since)
    };
    lots.into_iter()
        .map(|(item, question, _)| (moves.home(&item), question))
        .find(|(item, _)| {
            !posed.contains(item) && !warmed(view, &today, item) && kept.has(item) && !put_off(item)
        })
}

fn posed_since(
    conn: &Connection,
    since: i64,
    moves: &super::state::Moves,
) -> rusqlite::Result<BTreeSet<String>> {
    conn.prepare(
        "SELECT i.item FROM task_items i JOIN tasks k ON k.task_no = i.task_no
           JOIN turns t ON t.turn_no = k.turn_no
          WHERE t.at_ms >= ?1
            AND (SELECT count(*) FROM task_items n WHERE n.task_no = k.task_no) <= ?2",
    )?
    .query_map([since, MOST_NAMED], |r| r.get::<_, String>(0))?
    .map(|item| item.map(|item| moves.home(&item)))
    .collect()
}

pub(crate) fn crowded(conn: &Connection, turn_no: i64) -> Option<String> {
    let item: String = conn
        .query_row(
            "SELECT l.item FROM turns t JOIN lots l ON l.day = t.day
               JOIN tasks k ON k.turn_no = t.turn_no
               JOIN task_items i ON i.task_no = k.task_no AND i.item = l.item
              WHERE t.turn_no = ?1
                AND (SELECT count(*) FROM task_items n WHERE n.task_no = k.task_no) > ?2
              ORDER BY l.nth LIMIT 1",
            [turn_no, MOST_NAMED],
            |r| r.get(0),
        )
        .optional()
        .ok()??;
    Some(format!(
        "{item} was drawn by lot, and a question that names more than {MOST_NAMED} items says little about any of them: set {item} in a question of its own"
    ))
}

pub(crate) fn adds_a_drawn_item(
    conn: &Connection,
    turn_no: i64,
    task_no: i64,
    items: &[String],
) -> Result<bool, String> {
    let moves = super::state::Moves::load(conn);
    let homes = |sql: &str, number: i64| -> Result<BTreeSet<String>, String> {
        conn.prepare(sql)
            .and_then(|mut statement| {
                statement
                    .query_map([number], |r| r.get::<_, String>(0))?
                    .map(|item| item.map(|item| moves.home(&item)))
                    .collect()
            })
            .map_err(fail)
    };
    let drawn = homes(
        "SELECT l.item FROM lots l JOIN turns t ON t.day = l.day WHERE t.turn_no = ?1",
        turn_no,
    )?;
    if drawn.is_empty() {
        return Ok(false);
    }
    let there = homes("SELECT item FROM task_items WHERE task_no = ?1", task_no)?;
    Ok(items
        .iter()
        .map(|item| moves.home(item))
        .any(|item| drawn.contains(&item) && !there.contains(&item)))
}

pub(crate) fn fact(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Option<(String, String)> {
    let (view, target) = found(conn, view, target, now_ms)?;
    if standing::no_checks(conn)
        || super::facts::answers_only(conn, super::facts::sitting_start(conn, now_ms))
    {
        return None;
    }
    let (item, question) = waiting(conn, view, target, now_ms)?;
    let titled = |id: &str, most: usize| -> String {
        untried::full_title(view, id).chars().take(most).collect()
    };
    let like = question
        .filter(|question| view.items.contains_key(question))
        .map(|question| {
            format!(
                " Ask in full what the real test's {question} ({}) needs of it, not only an easy piece.",
                titled(&question, 90)
            )
        });
    Some((
        format!(
            " Drawn by lot to see what has stayed: {item} ({}). Set it before anything new, unless they ask for something else, as a task of its own with it in its items. Teach, hint and warn of nothing first.",
            titled(&item, 60)
        ),
        format!(
            " Make it one whole question at the level of the real test, in a case they have not met.{}",
            like.unwrap_or_default()
        ),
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
    let over: Vec<&RecordTarget> = view?
        .targets
        .iter()
        .filter(|target| {
            conn.query_row(
                "SELECT value FROM meta WHERE key = 'mark_asked:' || ?1",
                [&target.slug],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|asked| asked == now_ms.to_string())
        })
        .collect();
    let example = &over.first()?.slug;
    let named: Vec<String> = over
        .iter()
        .map(|target| format!("{} ({})", target.label, target.slug))
        .collect();
    Some(format!(
        " Over, with no mark on the record: {}. Say once, in one sentence, that they can give you the mark when it is back; when they do, send test_mark \"{example} 31/40\" with that test's own name and their mark.",
        named.join(", ")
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
