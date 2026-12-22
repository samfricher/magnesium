use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};

use crate::workspace::Workspace;

pub(crate) const STORE_FILE: &str = "record.sqlite";
pub(crate) const VERSION: i64 = 10;
pub(super) const WAIT: Duration = Duration::from_secs(5);

#[cfg(test)]
const SCHEMA_1: &str = include_str!("schema_1.sql");

#[cfg(test)]
const SCHEMA_2: &str = include_str!("schema_2.sql");

#[cfg(test)]
const SCHEMA_6: &str = include_str!("schema_6.sql");

#[cfg(test)]
const SCHEMA_7: &str = include_str!("schema_7.sql");

#[cfg(test)]
const SCHEMA_8: &str = include_str!("schema_8.sql");

#[cfg(test)]
const SCHEMA_9: &str = include_str!("schema_9.sql");

const FROM_1_TO_2: &str = r#"
DROP VIEW IF EXISTS marks;
CREATE TABLE corrections_2(
  correction_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','awaiting_second','practised','helped','missed','disputed','test')),
  why TEXT NOT NULL,
  note TEXT,
  at_ms INTEGER NOT NULL
);
INSERT INTO corrections_2(answer_no, item, turn_no, mark, outcome, why, note, at_ms)
SELECT answer_no, item, turn_no, mark, outcome, why, note, at_ms FROM corrections ORDER BY at_ms, rowid;
DROP TABLE corrections;
ALTER TABLE corrections_2 RENAME TO corrections;
DROP TRIGGER IF EXISTS answer_items_settled_once;
DROP TRIGGER IF EXISTS tasks_closed_once;
ALTER TABLE tasks ADD COLUMN key TEXT CHECK (key IS NULL OR key IN ('computed','written'));
UPDATE meta SET value = '2' WHERE key = 'version';
"#;

const FROM_2_TO_3: &str = r#"
DROP VIEW IF EXISTS marks;
ALTER TABLE answer_items ADD COLUMN error TEXT CHECK (error IS NULL OR error IN ('slip','gap'));
ALTER TABLE corrections ADD COLUMN error TEXT CHECK (error IS NULL OR error IN ('slip','gap'));
UPDATE meta SET value = '3' WHERE key = 'version';
"#;

const FROM_3_TO_4: &str = r#"
CREATE TABLE IF NOT EXISTS computes(
  receipt TEXT PRIMARY KEY,
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS computes_kept BEFORE DELETE ON computes
BEGIN SELECT RAISE(ABORT, 'the record keeps every compute receipt'); END;
CREATE TRIGGER IF NOT EXISTS computes_written_once BEFORE UPDATE ON computes
BEGIN SELECT RAISE(ABORT, 'a compute receipt is written once'); END;
UPDATE meta SET value = '4' WHERE key = 'version';
"#;

const FROM_4_TO_5: &str = r#"
UPDATE meta SET value = '5' WHERE key = 'version';
"#;

const GUESS: &str =
    "ALTER TABLE answers ADD COLUMN guess INTEGER CHECK (guess IS NULL OR guess IN (0,1))";

const FROM_5_TO_6: &str = r#"
UPDATE meta SET value = '6' WHERE key = 'version';
"#;

const CORRECTED_SOURCE: &str = "ALTER TABLE corrections ADD COLUMN source TEXT CHECK (source IS NULL OR source IN ('closed','open','peeked'))";

const FROM_6_TO_7: &str = r#"
DROP VIEW IF EXISTS marks;
UPDATE meta SET value = '7' WHERE key = 'version';
"#;

const FROM_7_TO_8: &str = r#"
DROP VIEW IF EXISTS marks;
UPDATE meta SET value = '8' WHERE key = 'version';
"#;

const FROM_8_TO_9: &str = r#"
UPDATE meta SET value = '9' WHERE key = 'version';
"#;

const TASK_OPENINGS: &str = r#"
CREATE TABLE IF NOT EXISTS task_openings(
  task_no INTEGER NOT NULL REFERENCES tasks(task_no),
  opening_no INTEGER NOT NULL REFERENCES openings(opening_no),
  PRIMARY KEY(task_no, opening_no)
) STRICT;
CREATE TRIGGER IF NOT EXISTS task_openings_kept BEFORE DELETE ON task_openings
BEGIN SELECT RAISE(ABORT, 'the record keeps which written task each task asks'); END;
CREATE TRIGGER IF NOT EXISTS task_openings_written_once BEFORE UPDATE ON task_openings
BEGIN SELECT RAISE(ABORT, 'which written task a task asks is written once'); END;
"#;

const FROM_9_TO_10: &str = r#"
DROP VIEW IF EXISTS noticed;
UPDATE meta SET value = '10' WHERE key = 'version';
"#;

const OPEN_RECORD: &str = r#"
CREATE TABLE IF NOT EXISTS standing(
  standing_no INTEGER PRIMARY KEY,
  turn_no INTEGER REFERENCES turns(turn_no),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS standing_kept BEFORE DELETE ON standing
BEGIN SELECT RAISE(ABORT, 'the record keeps every standing request'); END;
CREATE TRIGGER IF NOT EXISTS standing_written_once BEFORE UPDATE ON standing
BEGIN SELECT RAISE(ABORT, 'a standing request is written once'); END;

CREATE TABLE IF NOT EXISTS standing_ends(
  standing_no INTEGER PRIMARY KEY REFERENCES standing(standing_no),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS standing_ends_kept BEFORE DELETE ON standing_ends
BEGIN SELECT RAISE(ABORT, 'the record keeps when a standing request ended'); END;
CREATE TRIGGER IF NOT EXISTS standing_ends_written_once BEFORE UPDATE ON standing_ends
BEGIN SELECT RAISE(ABORT, 'the end of a standing request is written once'); END;

CREATE TABLE IF NOT EXISTS observations(
  observation_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  answer_no INTEGER REFERENCES answers(answer_no),
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  kind TEXT NOT NULL CHECK (kind IN ('gap','used')),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL,
  UNIQUE(turn_no, item)
) STRICT;
CREATE INDEX IF NOT EXISTS observations_item ON observations(item, observation_no);
CREATE TRIGGER IF NOT EXISTS observations_kept BEFORE DELETE ON observations
BEGIN SELECT RAISE(ABORT, 'the record keeps every observation'); END;
CREATE TRIGGER IF NOT EXISTS observations_written_once BEFORE UPDATE ON observations
BEGIN SELECT RAISE(ABORT, 'an observation is written once'); END;

CREATE TABLE IF NOT EXISTS observation_strikes(
  strike_no INTEGER PRIMARY KEY,
  observation_no INTEGER NOT NULL REFERENCES observations(observation_no),
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS observation_strikes_row ON observation_strikes(observation_no, strike_no);
CREATE TRIGGER IF NOT EXISTS observation_strikes_kept BEFORE DELETE ON observation_strikes
BEGIN SELECT RAISE(ABORT, 'the record keeps every strike'); END;
CREATE TRIGGER IF NOT EXISTS observation_strikes_written_once BEFORE UPDATE ON observation_strikes
BEGIN SELECT RAISE(ABORT, 'a strike is written once'); END;

CREATE TABLE IF NOT EXISTS explained_as(
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  form TEXT NOT NULL CHECK (length(trim(form)) > 0),
  PRIMARY KEY(turn_no, item)
) STRICT;
CREATE INDEX IF NOT EXISTS explained_as_item ON explained_as(item, turn_no);
CREATE TRIGGER IF NOT EXISTS explained_as_kept BEFORE DELETE ON explained_as
BEGIN SELECT RAISE(ABORT, 'the record keeps the form of every explanation'); END;
CREATE TRIGGER IF NOT EXISTS explained_as_written_once BEFORE UPDATE ON explained_as
BEGIN SELECT RAISE(ABORT, 'the form of an explanation is written once'); END;

CREATE TABLE IF NOT EXISTS explained_strikes(
  strike_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL,
  item TEXT NOT NULL,
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL,
  FOREIGN KEY(turn_no, item) REFERENCES explained_as(turn_no, item)
) STRICT;
CREATE INDEX IF NOT EXISTS explained_strikes_row ON explained_strikes(turn_no, item, strike_no);
CREATE TRIGGER IF NOT EXISTS explained_strikes_kept BEFORE DELETE ON explained_strikes
BEGIN SELECT RAISE(ABORT, 'the record keeps every strike'); END;
CREATE TRIGGER IF NOT EXISTS explained_strikes_written_once BEFORE UPDATE ON explained_strikes
BEGIN SELECT RAISE(ABORT, 'a strike is written once'); END;

CREATE VIEW IF NOT EXISTS noticed AS
  SELECT o.turn_no, o.item, o.kind AS saw, o.text AS words, o.at_ms
    FROM observations o
   WHERE coalesce((SELECT s.struck FROM observation_strikes s
                    WHERE s.observation_no = o.observation_no ORDER BY s.strike_no DESC LIMIT 1), 0) = 0
     AND coalesce((SELECT s.struck FROM answer_strikes s
                    WHERE s.answer_no = o.answer_no ORDER BY s.strike_no DESC LIMIT 1), 0) = 0
  UNION ALL
  SELECT e.turn_no, e.item, 'explained', e.form, t.at_ms
    FROM explained_as e JOIN turns t ON t.turn_no = e.turn_no
   WHERE coalesce((SELECT s.struck FROM explained_strikes s
                    WHERE s.turn_no = e.turn_no AND s.item = e.item ORDER BY s.strike_no DESC LIMIT 1), 0) = 0;

CREATE TABLE IF NOT EXISTS answer_strikes(
  strike_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS answer_strikes_answer ON answer_strikes(answer_no, strike_no);
CREATE TRIGGER IF NOT EXISTS answer_strikes_kept BEFORE DELETE ON answer_strikes
BEGIN SELECT RAISE(ABORT, 'the record keeps every strike'); END;
CREATE TRIGGER IF NOT EXISTS answer_strikes_written_once BEFORE UPDATE ON answer_strikes
BEGIN SELECT RAISE(ABORT, 'a strike is written once'); END;
"#;

const ITEM_MOVES: &str = r#"
CREATE TABLE IF NOT EXISTS item_moves(
  move_no INTEGER PRIMARY KEY,
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  moved_to TEXT CHECK (moved_to IS NULL OR (length(trim(moved_to)) > 0 AND moved_to <> item)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS item_moves_item ON item_moves(item, move_no);
CREATE TRIGGER IF NOT EXISTS item_moves_kept BEFORE DELETE ON item_moves
BEGIN SELECT RAISE(ABORT, 'the record keeps every item move'); END;
CREATE TRIGGER IF NOT EXISTS item_moves_written_once BEFORE UPDATE ON item_moves
BEGIN SELECT RAISE(ABORT, 'an item move is written once'); END;
"#;

const EARLIER_ANSWERS: &str = r#"
CREATE TABLE IF NOT EXISTS earlier_answers(
  answer TEXT PRIMARY KEY CHECK (length(trim(answer)) > 0),
  answered_ms INTEGER NOT NULL,
  question TEXT NOT NULL,
  paper TEXT,
  paper_question TEXT,
  label TEXT NOT NULL,
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','declined')),
  marks REAL,
  out_of REAL,
  help TEXT NOT NULL CHECK (help IN ('none','hint','step','solution')),
  confidence TEXT CHECK (confidence IS NULL OR confidence IN ('sure','unsure','guess')),
  cold INTEGER NOT NULL CHECK (cold IN (0,1)),
  slow INTEGER NOT NULL CHECK (slow IN (0,1)),
  seconds INTEGER,
  kind TEXT,
  no_start INTEGER NOT NULL CHECK (no_start IN (0,1)),
  learner_event TEXT,
  observation TEXT,
  session TEXT,
  imported_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS earlier_answers_when ON earlier_answers(answered_ms, answer);
CREATE TRIGGER IF NOT EXISTS earlier_answers_kept BEFORE DELETE ON earlier_answers
BEGIN SELECT RAISE(ABORT, 'the record keeps every earlier answer'); END;
CREATE TRIGGER IF NOT EXISTS earlier_answers_written_once BEFORE UPDATE ON earlier_answers
BEGIN SELECT RAISE(ABORT, 'an earlier answer is written once'); END;

CREATE TABLE IF NOT EXISTS earlier_corrections(
  correction_no INTEGER PRIMARY KEY,
  answer TEXT NOT NULL REFERENCES earlier_answers(answer),
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','declined')),
  marks REAL,
  help TEXT NOT NULL CHECK (help IN ('none','hint','step','solution')),
  cold INTEGER NOT NULL CHECK (cold IN (0,1)),
  slow INTEGER NOT NULL CHECK (slow IN (0,1)),
  kind TEXT,
  no_start INTEGER NOT NULL CHECK (no_start IN (0,1)),
  imported_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS earlier_corrections_answer ON earlier_corrections(answer, correction_no);
CREATE TRIGGER IF NOT EXISTS earlier_corrections_kept BEFORE DELETE ON earlier_corrections
BEGIN SELECT RAISE(ABORT, 'the record keeps every correction of an earlier answer'); END;
CREATE TRIGGER IF NOT EXISTS earlier_corrections_written_once BEFORE UPDATE ON earlier_corrections
BEGIN SELECT RAISE(ABORT, 'a correction of an earlier answer is written once; a later one is added beside it'); END;
"#;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT OR IGNORE INTO meta VALUES('version', '10');

CREATE TABLE IF NOT EXISTS turns(
  turn_no INTEGER PRIMARY KEY,
  turn_id TEXT NOT NULL UNIQUE,
  thread TEXT NOT NULL,
  target TEXT,
  at_ms INTEGER NOT NULL,
  day TEXT NOT NULL,
  message TEXT NOT NULL CHECK (message IN ('answer','question','explain','talk')),
  learner_event TEXT,
  learner_reported INTEGER NOT NULL DEFAULT 0 CHECK (learner_reported IN (0,1)),
  reply_event TEXT,
  record_json TEXT NOT NULL CHECK (json_valid(record_json))
);
CREATE INDEX IF NOT EXISTS turns_thread ON turns(thread, turn_no);

CREATE TABLE IF NOT EXISTS touches(
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL,
  how TEXT NOT NULL CHECK (how IN ('explained','hinted','worked','read')),
  PRIMARY KEY(turn_no, item, how)
);
CREATE INDEX IF NOT EXISTS touches_item ON touches(item, turn_no);

CREATE TABLE IF NOT EXISTS tasks(
  task_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  thread TEXT NOT NULL,
  ref TEXT NOT NULL,
  posed TEXT NOT NULL CHECK (posed IN ('step_supplied','as_source','new_setting')),
  closed_turn INTEGER REFERENCES turns(turn_no),
  key TEXT CHECK (key IS NULL OR key IN ('computed','written'))
);
CREATE INDEX IF NOT EXISTS tasks_thread ON tasks(thread, task_no);

CREATE TABLE IF NOT EXISTS task_items(
  task_no INTEGER NOT NULL REFERENCES tasks(task_no),
  item TEXT NOT NULL,
  PRIMARY KEY(task_no, item)
);
CREATE INDEX IF NOT EXISTS task_items_item ON task_items(item);

CREATE TABLE IF NOT EXISTS answers(
  answer_no INTEGER PRIMARY KEY,
  answer_id TEXT NOT NULL UNIQUE,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  task_no INTEGER REFERENCES tasks(task_no),
  kind TEXT NOT NULL CHECK (kind IN ('practice','test')),
  test TEXT,
  posed TEXT CHECK (posed IS NULL OR posed IN ('step_supplied','as_source','new_setting')),
  help TEXT NOT NULL CHECK (help IN ('none','hint','step','solution')),
  confidence TEXT CHECK (confidence IS NULL OR confidence IN ('sure','unsure','guess')),
  source TEXT CHECK (source IS NULL OR source IN ('closed','open','peeked')),
  at_ms INTEGER NOT NULL,
  day TEXT NOT NULL,
  ref TEXT,
  guess INTEGER CHECK (guess IS NULL OR guess IN (0,1))
);
CREATE INDEX IF NOT EXISTS answers_task ON answers(task_no, answer_no);

CREATE TABLE IF NOT EXISTS answer_items(
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','awaiting_second','practised','helped','missed','disputed','test')),
  why TEXT NOT NULL,
  error TEXT CHECK (error IS NULL OR error IN ('slip','gap')),
  PRIMARY KEY(answer_no, item)
);
CREATE INDEX IF NOT EXISTS answer_items_item ON answer_items(item, answer_no);

CREATE TABLE IF NOT EXISTS notes(
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  text TEXT NOT NULL,
  PRIMARY KEY(answer_no, item)
);

CREATE TABLE IF NOT EXISTS choices(
  choice_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL,
  target TEXT,
  choice TEXT NOT NULL CHECK (choice IN ('set_aside','cut','back')),
  holds TEXT,
  at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS choices_item ON choices(item, choice_no);

CREATE TABLE IF NOT EXISTS wishes(
  wish_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  wish TEXT NOT NULL CHECK (wish IN ('answers_only')),
  state INTEGER NOT NULL CHECK (state IN (0,1)),
  at_ms INTEGER NOT NULL
);

CREATE TRIGGER IF NOT EXISTS turns_kept BEFORE DELETE ON turns
BEGIN SELECT RAISE(ABORT, 'the record keeps every turn'); END;
CREATE TRIGGER IF NOT EXISTS turns_written_once BEFORE UPDATE ON turns
WHEN OLD.reply_event IS NOT NULL OR NEW.turn_id IS NOT OLD.turn_id OR NEW.thread IS NOT OLD.thread
  OR NEW.target IS NOT OLD.target OR NEW.at_ms IS NOT OLD.at_ms OR NEW.day IS NOT OLD.day
  OR NEW.message IS NOT OLD.message OR NEW.learner_event IS NOT OLD.learner_event
  OR NEW.learner_reported IS NOT OLD.learner_reported OR NEW.record_json IS NOT OLD.record_json
BEGIN SELECT RAISE(ABORT, 'a turn is written once; only its reply is added'); END;
CREATE TRIGGER IF NOT EXISTS touches_kept BEFORE DELETE ON touches
BEGIN SELECT RAISE(ABORT, 'the record keeps every touch'); END;
CREATE TRIGGER IF NOT EXISTS touches_written_once BEFORE UPDATE ON touches
BEGIN SELECT RAISE(ABORT, 'a touch is written once'); END;
CREATE TRIGGER IF NOT EXISTS tasks_kept BEFORE DELETE ON tasks
BEGIN SELECT RAISE(ABORT, 'the record keeps every task'); END;
CREATE TRIGGER IF NOT EXISTS tasks_closed_only_once BEFORE UPDATE ON tasks
WHEN OLD.closed_turn IS NOT NULL OR NEW.turn_no IS NOT OLD.turn_no OR NEW.thread IS NOT OLD.thread
  OR NEW.ref IS NOT OLD.ref OR NEW.posed IS NOT OLD.posed OR NEW.key IS NOT OLD.key
BEGIN SELECT RAISE(ABORT, 'a task is closed once and never changed'); END;
CREATE TRIGGER IF NOT EXISTS task_items_kept BEFORE DELETE ON task_items
BEGIN SELECT RAISE(ABORT, 'the record keeps every task item'); END;
CREATE TRIGGER IF NOT EXISTS task_items_written_once BEFORE UPDATE ON task_items
BEGIN SELECT RAISE(ABORT, 'a task item is written once'); END;
CREATE TRIGGER IF NOT EXISTS answers_kept BEFORE DELETE ON answers
BEGIN SELECT RAISE(ABORT, 'the record keeps every answer'); END;
CREATE TRIGGER IF NOT EXISTS answers_written_once BEFORE UPDATE ON answers
BEGIN SELECT RAISE(ABORT, 'an answer is written once'); END;
CREATE TRIGGER IF NOT EXISTS answer_items_kept BEFORE DELETE ON answer_items
BEGIN SELECT RAISE(ABORT, 'the record keeps every mark'); END;
CREATE TRIGGER IF NOT EXISTS answer_items_written_once BEFORE UPDATE ON answer_items
BEGIN SELECT RAISE(ABORT, 'a mark is written once; a correction is added beside it'); END;
CREATE TRIGGER IF NOT EXISTS notes_kept BEFORE DELETE ON notes
BEGIN SELECT RAISE(ABORT, 'the record keeps every note'); END;
CREATE TRIGGER IF NOT EXISTS notes_written_once BEFORE UPDATE ON notes
BEGIN SELECT RAISE(ABORT, 'a note is written once'); END;
CREATE TRIGGER IF NOT EXISTS choices_kept BEFORE DELETE ON choices
BEGIN SELECT RAISE(ABORT, 'the record keeps every choice'); END;
CREATE TRIGGER IF NOT EXISTS choices_written_once BEFORE UPDATE ON choices
BEGIN SELECT RAISE(ABORT, 'a choice is written once'); END;
CREATE TRIGGER IF NOT EXISTS wishes_kept BEFORE DELETE ON wishes
BEGIN SELECT RAISE(ABORT, 'the record keeps every wish'); END;
CREATE TRIGGER IF NOT EXISTS wishes_written_once BEFORE UPDATE ON wishes
BEGIN SELECT RAISE(ABORT, 'a wish is written once'); END;

CREATE TABLE IF NOT EXISTS threads(
  thread TEXT PRIMARY KEY,
  opened_ms INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS threads_kept BEFORE DELETE ON threads
BEGIN SELECT RAISE(ABORT, 'the record keeps every conversation'); END;
CREATE TRIGGER IF NOT EXISTS threads_written_once BEFORE UPDATE ON threads
BEGIN SELECT RAISE(ABORT, 'a conversation is opened once'); END;

CREATE TABLE IF NOT EXISTS corrections(
  correction_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','awaiting_second','practised','helped','missed','disputed','test')),
  why TEXT NOT NULL,
  note TEXT,
  at_ms INTEGER NOT NULL,
  error TEXT CHECK (error IS NULL OR error IN ('slip','gap')),
  source TEXT CHECK (source IS NULL OR source IN ('closed','open','peeked'))
);
CREATE INDEX IF NOT EXISTS corrections_mark ON corrections(answer_no, item, correction_no);
CREATE TRIGGER IF NOT EXISTS corrections_kept BEFORE DELETE ON corrections
BEGIN SELECT RAISE(ABORT, 'the record keeps every correction'); END;
CREATE TRIGGER IF NOT EXISTS corrections_written_once BEFORE UPDATE ON corrections
BEGIN SELECT RAISE(ABORT, 'a correction is written once; a later one is added beside it'); END;

CREATE TABLE IF NOT EXISTS disputes(
  dispute_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS disputes_mark ON disputes(answer_no, item);
CREATE TRIGGER IF NOT EXISTS disputes_kept BEFORE DELETE ON disputes
BEGIN SELECT RAISE(ABORT, 'the record keeps every disputed mark'); END;
CREATE TRIGGER IF NOT EXISTS disputes_written_once BEFORE UPDATE ON disputes
BEGIN SELECT RAISE(ABORT, 'a disputed mark is written once'); END;

CREATE TABLE IF NOT EXISTS sitting_ends(
  turn_no INTEGER PRIMARY KEY REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS sitting_ends_kept BEFORE DELETE ON sitting_ends
BEGIN SELECT RAISE(ABORT, 'the record keeps every sitting end'); END;
CREATE TRIGGER IF NOT EXISTS sitting_ends_written_once BEFORE UPDATE ON sitting_ends
BEGIN SELECT RAISE(ABORT, 'a sitting end is written once'); END;

CREATE TABLE IF NOT EXISTS openings(
  opening_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  target TEXT,
  ref TEXT NOT NULL,
  items_json TEXT NOT NULL CHECK (json_valid(items_json) AND json_type(items_json) = 'array'),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  key TEXT NOT NULL CHECK (length(trim(key)) > 0),
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS openings_kept BEFORE DELETE ON openings
BEGIN SELECT RAISE(ABORT, 'the record keeps every opening task'); END;
CREATE TRIGGER IF NOT EXISTS openings_written_once BEFORE UPDATE ON openings
BEGIN SELECT RAISE(ABORT, 'an opening task is written once'); END;

CREATE TABLE IF NOT EXISTS amendments(
  amendment_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL,
  record_json TEXT NOT NULL CHECK (json_valid(record_json))
);
CREATE TRIGGER IF NOT EXISTS amendments_kept BEFORE DELETE ON amendments
BEGIN SELECT RAISE(ABORT, 'the record keeps every amendment'); END;
CREATE TRIGGER IF NOT EXISTS amendments_written_once BEFORE UPDATE ON amendments
BEGIN SELECT RAISE(ABORT, 'an amendment is written once'); END;

CREATE TABLE IF NOT EXISTS computes(
  receipt TEXT PRIMARY KEY,
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS computes_kept BEFORE DELETE ON computes
BEGIN SELECT RAISE(ABORT, 'the record keeps every compute receipt'); END;
CREATE TRIGGER IF NOT EXISTS computes_written_once BEFORE UPDATE ON computes
BEGIN SELECT RAISE(ABORT, 'a compute receipt is written once'); END;

CREATE TABLE IF NOT EXISTS item_state_proj(
  item TEXT PRIMARY KEY,
  state TEXT NOT NULL CHECK (json_valid(state))
) STRICT, WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS calibration_proj(
  item TEXT NOT NULL,
  confidence TEXT NOT NULL CHECK (confidence IN ('sure','unsure','guess')),
  answers INTEGER NOT NULL CHECK (answers > 0),
  right INTEGER NOT NULL CHECK (right BETWEEN 0 AND answers),
  PRIMARY KEY(item, confidence)
) STRICT, WITHOUT ROWID;

CREATE VIEW IF NOT EXISTS turn_kinds AS
SELECT t.turn_no AS turn_no, t.at_ms AS at_ms,
       CASE WHEN EXISTS(SELECT 1 FROM answers a WHERE a.turn_no = t.turn_no) THEN 'answer'
            ELSE coalesce(
              (SELECT json_extract(m.record_json, '$.message') FROM amendments m
                WHERE m.turn_no = t.turn_no AND json_extract(m.record_json, '$.message') IS NOT NULL
                ORDER BY m.amendment_no DESC LIMIT 1),
              t.message) END AS message
  FROM turns t;

CREATE VIEW IF NOT EXISTS marks AS
SELECT i.answer_no AS answer_no, i.item AS item,
       coalesce(c.mark, i.mark) AS mark,
       CASE WHEN coalesce(c.outcome, i.outcome) IN ('awaiting_second','disputed') THEN 'pass'
            ELSE coalesce(c.outcome, i.outcome) END AS outcome,
       CASE WHEN coalesce(c.outcome, i.outcome) = 'disputed' THEN 'from a blank page; a second marking that disagreed is no longer counted'
            ELSE coalesce(c.why, i.why) END AS why,
       i.mark AS first_mark, c.turn_no AS corrected_turn,
       CASE WHEN c.correction_no IS NULL THEN i.error ELSE c.error END AS error,
       coalesce((SELECT s.source FROM corrections s
                  WHERE s.answer_no = i.answer_no AND s.source IS NOT NULL
                  ORDER BY s.correction_no DESC LIMIT 1), a.source) AS source
  FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
  LEFT JOIN corrections c ON c.answer_no = i.answer_no AND c.item = i.item
   AND c.correction_no = (SELECT max(d.correction_no) FROM corrections d
                           WHERE d.answer_no = i.answer_no AND d.item = i.item);
"#;

const CHECK_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS task_words(
  task_no INTEGER PRIMARY KEY REFERENCES tasks(task_no),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS task_words_kept BEFORE DELETE ON task_words
BEGIN SELECT RAISE(ABORT, 'the record keeps every task as it was posed'); END;
CREATE TRIGGER IF NOT EXISTS task_words_written_once BEFORE UPDATE ON task_words
BEGIN SELECT RAISE(ABORT, 'a task''s words are written once'); END;

CREATE TABLE IF NOT EXISTS checks(
  check_no INTEGER PRIMARY KEY,
  task_no INTEGER UNIQUE REFERENCES tasks(task_no),
  opening_no INTEGER UNIQUE REFERENCES openings(opening_no),
  kind TEXT NOT NULL CHECK (kind IN ('expr','script')),
  source TEXT NOT NULL CHECK (length(trim(source)) > 0),
  expected TEXT NOT NULL,
  at_ms INTEGER NOT NULL,
  CHECK ((task_no IS NULL) <> (opening_no IS NULL))
) STRICT;
CREATE TRIGGER IF NOT EXISTS checks_kept BEFORE DELETE ON checks
BEGIN SELECT RAISE(ABORT, 'the record keeps every check written before a task was posed'); END;
CREATE TRIGGER IF NOT EXISTS checks_written_once BEFORE UPDATE ON checks
BEGIN SELECT RAISE(ABORT, 'a check is written once, before its task is answered'); END;

CREATE TABLE IF NOT EXISTS answer_checks(
  answer_no INTEGER PRIMARY KEY REFERENCES answers(answer_no),
  check_no INTEGER NOT NULL REFERENCES checks(check_no),
  given TEXT NOT NULL,
  verdict TEXT NOT NULL CHECK (verdict IN ('pass','fail','error')),
  expected TEXT,
  why TEXT,
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER IF NOT EXISTS answer_checks_kept BEFORE DELETE ON answer_checks
BEGIN SELECT RAISE(ABORT, 'the record keeps every check''s verdict'); END;
CREATE TRIGGER IF NOT EXISTS answer_checks_written_once BEFORE UPDATE ON answer_checks
BEGIN SELECT RAISE(ABORT, 'a check''s verdict is written once'); END;

CREATE TABLE IF NOT EXISTS second_opinions(
  opinion_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  dispute_no INTEGER REFERENCES disputes(dispute_no),
  verdict TEXT NOT NULL CHECK (verdict IN ('right','partly','wrong','unclear')),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS second_opinions_answer ON second_opinions(answer_no, opinion_no);
CREATE TRIGGER IF NOT EXISTS second_opinions_kept BEFORE DELETE ON second_opinions
BEGIN SELECT RAISE(ABORT, 'the record keeps every second marking'); END;
CREATE TRIGGER IF NOT EXISTS second_opinions_written_once BEFORE UPDATE ON second_opinions
BEGIN SELECT RAISE(ABORT, 'a second marking is written once'); END;
"#;

pub(crate) fn fail(error: impl std::fmt::Display) -> String {
    format!("record: {error}")
}

pub(crate) fn path(workspace: &Workspace) -> PathBuf {
    workspace.control().join(STORE_FILE)
}

fn refuse_links(path: &Path) -> Result<(), String> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let candidate = PathBuf::from(format!("{}{suffix}", path.display()));
        if std::fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(fail("a symlinked record store is not allowed"));
        }
    }
    Ok(())
}

fn create_private(path: &Path) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(fail(e)),
    }
}

thread_local! {
    static KEPT_OPEN: RefCell<Option<Vec<Record>>> = const { RefCell::new(None) };
    #[cfg(test)]
    pub(crate) static OPENINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn connect(path: &Path, flags: OpenFlags) -> Result<Connection, String> {
    #[cfg(test)]
    OPENINGS.set(OPENINGS.get() + 1);
    Connection::open_with_flags(path, flags).map_err(fail)
}

pub(crate) struct OpenedOnce(());

impl OpenedOnce {
    pub(crate) fn begin() -> Self {
        KEPT_OPEN.with_borrow_mut(|kept| *kept = Some(Vec::new()));
        Self(())
    }
}

impl Drop for OpenedOnce {
    fn drop(&mut self) {
        drop(KEPT_OPEN.take());
    }
}

#[derive(Debug)]
pub(crate) struct Record {
    conn: Option<Connection>,
    path: PathBuf,
    waiting: Option<String>,
}

impl Record {
    fn kept_open(path: &Path) -> Option<Self> {
        KEPT_OPEN.with_borrow_mut(|kept| {
            let kept = kept.as_mut()?;
            let at = kept.iter().position(|record| record.path == path)?;
            Some(kept.swap_remove(at))
        })
    }

    fn reading_only(self, only: bool) -> Result<Self, String> {
        self.pragma_update(None, "query_only", only).map_err(fail)?;
        Ok(self)
    }
}

impl Deref for Record {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("open until it is dropped")
    }
}

impl DerefMut for Record {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("open until it is dropped")
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        let _ = KEPT_OPEN.try_with(|kept| {
            if let Ok(mut kept) = kept.try_borrow_mut()
                && let Some(kept) = kept.as_mut()
                && conn.is_autocommit()
            {
                kept.push(Self {
                    conn: Some(conn),
                    path: std::mem::take(&mut self.path),
                    waiting: self.waiting.take(),
                });
            }
        });
    }
}

pub(crate) fn open(workspace: &Workspace) -> Result<Record, String> {
    let path = path(workspace);
    if let Some(record) = Record::kept_open(&path) {
        return record.reading_only(false);
    }
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    refuse_links(&path)?;
    create_private(&path)?;
    let conn = connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut conn = prepare(conn, || own_ids(workspace))?;
    if let Some(id) = folder_id(workspace)?
        && !owned(&conn, &id)?
    {
        conn.execute(
            "INSERT OR IGNORE INTO meta(key, value) VALUES('workspace_id', ?1)",
            [&id],
        )
        .map_err(fail)?;
        owned(&conn, &id)?;
    }
    let waiting = super::old_store::bring_in(workspace, &mut conn, crate::study_day::now_ms())?;
    Ok(Record {
        conn: Some(conn),
        path,
        waiting,
    })
}

pub(crate) fn open_and_say(workspace: &Workspace) -> Result<(Record, Option<String>), String> {
    let record = open(workspace)?;
    let waiting = record.waiting.clone();
    Ok((record, waiting))
}

fn own_ids(workspace: &Workspace) -> bool {
    !crate::course_map::names_items(workspace)
}

fn folder_id(workspace: &Workspace) -> Result<Option<String>, String> {
    if !workspace.configured() {
        return Ok(None);
    }
    workspace.id().map(Some).map_err(fail)
}

fn owned(conn: &Connection, id: &str) -> Result<bool, String> {
    let owner: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'workspace_id'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    match owner {
        Some(owner) if owner != id => Err(fail(
            "workspace_mismatch: this record belongs to another study folder",
        )),
        owner => Ok(owner.is_some()),
    }
}

pub(super) fn version(conn: &Connection) -> Result<i64, String> {
    let known: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta')",
            [],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if !known {
        return Ok(0);
    }
    let value: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            r.get(0)
        })
        .optional()
        .map_err(fail)?;
    Ok(value.and_then(|v| v.parse().ok()).unwrap_or(0))
}

pub(crate) fn open_read(workspace: &Workspace) -> Result<Option<Record>, String> {
    let path = path(workspace);
    if let Some(record) = Record::kept_open(&path) {
        return record.reading_only(true).map(Some);
    }
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    refuse_links(&path)?;
    let read = || -> Result<Connection, String> {
        let conn = connect(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .or_else(|_| connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY))?;
        crate::locks::wait(&conn, WAIT).map_err(fail)?;
        conn.execute_batch("PRAGMA temp_store=MEMORY;")
            .map_err(fail)?;
        Ok(conn)
    };
    let earlier = super::old_store::waits(workspace);
    if !earlier && !path.try_exists().map_err(fail)? {
        return Ok(None);
    }
    if KEPT_OPEN.with_borrow(Option::is_some) {
        return open(workspace)?.reading_only(true).map(Some);
    }
    let only_to_read = |conn| {
        only_to_read(workspace, conn).map(|conn| {
            Some(Record {
                conn: Some(conn),
                path: path.clone(),
                waiting: None,
            })
        })
    };
    if !earlier {
        let conn = read()?;
        if refuse_later(&conn)? == VERSION && whole(&conn) {
            if let Some(id) = folder_id(workspace)? {
                owned(&conn, &id)?;
            }
            return only_to_read(conn);
        }
    }
    drop(open(workspace)?);
    only_to_read(read()?)
}

fn only_to_read(workspace: &Workspace, conn: Connection) -> Result<Connection, String> {
    super::strikes::leave_out(&conn, || own_ids(workspace))?;
    conn.execute_batch("PRAGMA query_only=ON;").map_err(fail)?;
    Ok(conn)
}

#[cfg(test)]
pub(crate) fn in_memory() -> Result<Connection, String> {
    prepare(Connection::open_in_memory().map_err(fail)?, || true)
}

#[cfg(test)]
fn in_memory_as(schema: &str) -> Result<Connection, String> {
    let conn = Connection::open_in_memory().map_err(fail)?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")
        .map_err(fail)?;
    conn.execute_batch(schema).map_err(fail)?;
    Ok(conn)
}

#[cfg(test)]
pub(crate) fn in_memory_as_first_made() -> Result<Connection, String> {
    in_memory_as(SCHEMA_1)
}

#[cfg(test)]
pub(crate) fn in_memory_as_made_before_error_kinds() -> Result<Connection, String> {
    in_memory_as(SCHEMA_2)
}

#[cfg(test)]
pub(crate) fn in_memory_as_made_before_a_source_could_be_corrected() -> Result<Connection, String> {
    in_memory_as(SCHEMA_6)
}

#[cfg(test)]
pub(crate) fn in_memory_as_made_before_the_open_record() -> Result<Connection, String> {
    in_memory_as(SCHEMA_7)
}

#[cfg(test)]
pub(crate) fn in_memory_as_made_before_tasks_named_their_checks() -> Result<Connection, String> {
    in_memory_as(SCHEMA_8)
}

#[cfg(test)]
pub(crate) fn in_memory_as_made_before_the_log() -> Result<Connection, String> {
    in_memory_as(SCHEMA_9)
}

#[cfg(test)]
pub(crate) fn brought_up_to_date(conn: Connection) -> Result<Connection, String> {
    prepare(conn, || true)
}

const LOG_MODE_WAIT: Duration = Duration::from_secs(5);

fn keep_a_write_ahead_log(conn: &Connection) -> rusqlite::Result<()> {
    let until = std::time::Instant::now() + LOG_MODE_WAIT;
    loop {
        match conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(())) {
            Err(error)
                if std::time::Instant::now() < until
                    && matches!(
                        error.sqlite_error_code(),
                        Some(
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    ) =>
            {
                std::thread::sleep(Duration::from_millis(2));
            }
            done => return done,
        }
    }
}

pub(crate) fn refuse_later(conn: &Connection) -> Result<i64, String> {
    let found = version(conn)?;
    if found > VERSION {
        return Err(fail(format!(
            "this folder's record was written by a newer Magnesium (record version {found}; this one reads {VERSION} and older). Update Magnesium to go on."
        )));
    }
    Ok(found)
}

fn tune(conn: &Connection) -> Result<(), String> {
    crate::locks::wait(conn, WAIT).map_err(fail)?;
    keep_a_write_ahead_log(conn).map_err(fail)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;",
    )
    .map_err(fail)?;
    crate::workspace::apply_sync_policy(conn).map_err(fail)
}

fn prepare(mut conn: Connection, own_ids: impl FnOnce() -> bool) -> Result<Connection, String> {
    tune(&conn)?;
    if refuse_later(&conn)? < VERSION || !whole(&conn) {
        bring_up_to_date(&mut conn)?;
    }
    super::strikes::leave_out(&conn, own_ids)?;
    if !super::state::projections_current(&conn) {
        super::state::rebuild_projections(&mut conn)?;
    }
    Ok(conn)
}

fn whole(conn: &Connection) -> bool {
    [
        "SELECT ref FROM answers LIMIT 0",
        "SELECT no_checks FROM standing LIMIT 0",
        "SELECT lot_no FROM lots LIMIT 0",
        "SELECT mark_no FROM test_marks LIMIT 0",
    ]
    .iter()
    .all(|read| conn.prepare(read).is_ok())
}

fn bring_up_to_date(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    refuse_another_programs_file(&tx)?;
    refuse_later(&tx)?;
    if version(&tx)? == 1 {
        tx.execute_batch(FROM_1_TO_2).map_err(fail)?;
    }
    if version(&tx)? == 2 {
        tx.execute_batch(FROM_2_TO_3).map_err(fail)?;
    }
    if version(&tx)? == 3 {
        tx.execute_batch(FROM_3_TO_4).map_err(fail)?;
    }
    if version(&tx)? == 4 {
        tx.execute_batch(EARLIER_ANSWERS).map_err(fail)?;
        tx.execute_batch(CHECK_TABLES).map_err(fail)?;
        tx.execute_batch(FROM_4_TO_5).map_err(fail)?;
    }
    if version(&tx)? == 5 {
        if tx.prepare("SELECT guess FROM answers LIMIT 0").is_err() {
            tx.execute_batch(GUESS).map_err(fail)?;
        }
        tx.execute_batch(ITEM_MOVES).map_err(fail)?;
        tx.execute_batch(FROM_5_TO_6).map_err(fail)?;
    }
    if version(&tx)? == 6 {
        if tx
            .prepare("SELECT source FROM corrections LIMIT 0")
            .is_err()
        {
            tx.execute_batch(CORRECTED_SOURCE).map_err(fail)?;
        }
        tx.execute_batch(FROM_6_TO_7).map_err(fail)?;
    }
    if version(&tx)? == 7 {
        tx.execute_batch(FROM_7_TO_8).map_err(fail)?;
    }
    if version(&tx)? == 8 {
        tx.execute_batch(TASK_OPENINGS).map_err(fail)?;
        super::check::link_open_tasks(&tx)?;
        tx.execute_batch(FROM_8_TO_9).map_err(fail)?;
    }
    if version(&tx)? == 9 {
        tx.execute_batch(FROM_9_TO_10).map_err(fail)?;
    }
    for tables in [
        SCHEMA,
        OPEN_RECORD,
        EARLIER_ANSWERS,
        CHECK_TABLES,
        ITEM_MOVES,
        TASK_OPENINGS,
        super::log::TABLES,
        super::old_store::TABLES,
    ] {
        tx.execute_batch(tables).map_err(fail)?;
    }
    tx.execute_batch(super::lots::TABLES).map_err(fail)?;
    add_column(&tx, "answers", "ref", "TEXT")?;
    add_column(
        &tx,
        "standing",
        "no_checks",
        "INTEGER NOT NULL DEFAULT 0 CHECK (no_checks IN (0,1))",
    )?;
    tx.commit().map_err(fail)
}

fn refuse_another_programs_file(conn: &Connection) -> Result<(), String> {
    let foreign: bool = conn
        .query_row(
            "SELECT count(*) > 0 AND total(name = 'meta') = 0 FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .map_err(fail)?;
    if foreign {
        return Err(fail(
            "record.sqlite is not a Magnesium record, so nothing was changed in it",
        ));
    }
    Ok(())
}

pub(crate) fn record_compute_call(workspace: &Workspace, at_ms: i64) -> Result<(), String> {
    let call = crate::workspace::os_random_hex(8).map_err(fail)?;
    let conn = open(workspace)?;
    conn.execute(
        "INSERT INTO computes(receipt, at_ms) VALUES(?1, ?2)",
        rusqlite::params![format!("cmp_{call}"), at_ms],
    )
    .map_err(fail)?;
    Ok(())
}

fn add_column(conn: &Connection, table: &str, column: &str, kind: &str) -> Result<(), String> {
    if conn
        .prepare(&format!("SELECT {column} FROM {table} LIMIT 0"))
        .is_ok()
    {
        return Ok(());
    }
    match conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}")) {
        Ok(()) => Ok(()),
        Err(error) if error.to_string().contains("duplicate column name") => Ok(()),
        Err(error) => Err(fail(error)),
    }
}
