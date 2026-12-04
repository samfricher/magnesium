use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::workspace::Workspace;

pub(crate) const STORE_FILE: &str = "record.sqlite";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT OR IGNORE INTO meta VALUES('version', '1');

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
  closed_turn INTEGER REFERENCES turns(turn_no)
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
  ref TEXT
);

CREATE TABLE IF NOT EXISTS answer_items(
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','awaiting_second','practised','helped','missed','disputed','test')),
  why TEXT NOT NULL,
  PRIMARY KEY(answer_no, item)
);
CREATE INDEX IF NOT EXISTS answer_items_item ON answer_items(item, answer_no);

CREATE TABLE IF NOT EXISTS second_marks(
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  at_ms INTEGER NOT NULL,
  PRIMARY KEY(answer_no, item)
);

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
CREATE TRIGGER IF NOT EXISTS tasks_closed_once BEFORE UPDATE ON tasks
WHEN OLD.closed_turn IS NOT NULL OR NEW.turn_no IS NOT OLD.turn_no OR NEW.thread IS NOT OLD.thread
  OR NEW.ref IS NOT OLD.ref OR NEW.posed IS NOT OLD.posed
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
CREATE TRIGGER IF NOT EXISTS answer_items_settled_once BEFORE UPDATE ON answer_items
WHEN OLD.outcome <> 'awaiting_second' OR NEW.outcome NOT IN ('pass','disputed')
  OR NEW.mark IS NOT OLD.mark OR NEW.item IS NOT OLD.item OR NEW.answer_no IS NOT OLD.answer_no
BEGIN SELECT RAISE(ABORT, 'only a second marking settles a mark, once'); END;
CREATE TRIGGER IF NOT EXISTS second_marks_kept BEFORE DELETE ON second_marks
BEGIN SELECT RAISE(ABORT, 'the record keeps every second marking'); END;
CREATE TRIGGER IF NOT EXISTS second_marks_written_once BEFORE UPDATE ON second_marks
BEGIN SELECT RAISE(ABORT, 'a second marking is written once'); END;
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
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','awaiting_second','practised','helped','missed','disputed','test')),
  why TEXT NOT NULL,
  note TEXT,
  at_ms INTEGER NOT NULL,
  PRIMARY KEY(answer_no, item)
);
CREATE TRIGGER IF NOT EXISTS corrections_kept BEFORE DELETE ON corrections
BEGIN SELECT RAISE(ABORT, 'the record keeps every correction'); END;
CREATE TRIGGER IF NOT EXISTS corrections_settled_once BEFORE UPDATE ON corrections
WHEN OLD.outcome <> 'awaiting_second' OR NEW.outcome NOT IN ('pass','disputed')
  OR NEW.mark IS NOT OLD.mark OR NEW.item IS NOT OLD.item OR NEW.answer_no IS NOT OLD.answer_no
  OR NEW.turn_no IS NOT OLD.turn_no OR NEW.note IS NOT OLD.note OR NEW.at_ms IS NOT OLD.at_ms
BEGIN SELECT RAISE(ABORT, 'a correction is written once; only a second marking settles it'); END;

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

CREATE TABLE IF NOT EXISTS reply_amendments(
  amendment_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL,
  record_json TEXT NOT NULL CHECK (json_valid(record_json))
);
CREATE TRIGGER IF NOT EXISTS reply_amendments_kept BEFORE DELETE ON reply_amendments
BEGIN SELECT RAISE(ABORT, 'the record keeps every reply amendment'); END;
CREATE TRIGGER IF NOT EXISTS reply_amendments_written_once BEFORE UPDATE ON reply_amendments
BEGIN SELECT RAISE(ABORT, 'a reply amendment is written once'); END;

CREATE VIEW IF NOT EXISTS marks AS
SELECT i.answer_no AS answer_no, i.item AS item,
       coalesce(c.mark, i.mark) AS mark, coalesce(c.outcome, i.outcome) AS outcome,
       coalesce(c.why, i.why) AS why, i.mark AS first_mark, c.turn_no AS corrected_turn
  FROM answer_items i LEFT JOIN corrections c ON c.answer_no = i.answer_no AND c.item = i.item;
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

pub(crate) fn open(workspace: &Workspace) -> Result<Connection, String> {
    let path = path(workspace);
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    refuse_links(&path)?;
    create_private(&path)?;
    let conn =
        Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(fail)?;
    prepare(conn)
}

pub(crate) fn open_read(workspace: &Workspace) -> Result<Option<Connection>, String> {
    let path = path(workspace);
    crate::workspace::reject_symlink_components(&path, workspace.control()).map_err(fail)?;
    refuse_links(&path)?;
    if !path.try_exists().map_err(fail)? {
        return Ok(None);
    }
    let conn =
        Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(fail)?;
    conn.busy_timeout(Duration::from_secs(2)).map_err(fail)?;
    Ok(Some(conn))
}

#[cfg(test)]
pub(crate) fn in_memory() -> Result<Connection, String> {
    prepare(Connection::open_in_memory().map_err(fail)?)
}

fn prepare(conn: Connection) -> Result<Connection, String> {
    conn.busy_timeout(Duration::from_secs(5)).map_err(fail)?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")
        .map_err(fail)?;
    crate::workspace::apply_sync_policy(&conn).map_err(fail)?;
    conn.execute_batch(SCHEMA).map_err(fail)?;
    add_answer_ref(&conn)?;
    Ok(conn)
}

fn add_answer_ref(conn: &Connection) -> Result<(), String> {
    if conn.prepare("SELECT ref FROM answers LIMIT 0").is_ok() {
        return Ok(());
    }
    match conn.execute_batch("ALTER TABLE answers ADD COLUMN ref TEXT") {
        Ok(()) => Ok(()),
        Err(error) if error.to_string().contains("duplicate column name") => Ok(()),
        Err(error) => Err(fail(error)),
    }
}
