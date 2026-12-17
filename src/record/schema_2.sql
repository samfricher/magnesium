CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT OR IGNORE INTO meta VALUES('version', '2');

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
  at_ms INTEGER NOT NULL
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

CREATE VIEW IF NOT EXISTS marks AS
SELECT i.answer_no AS answer_no, i.item AS item,
       coalesce(c.mark, i.mark) AS mark,
       CASE WHEN coalesce(c.outcome, i.outcome) IN ('awaiting_second','disputed') THEN 'pass'
            ELSE coalesce(c.outcome, i.outcome) END AS outcome,
       CASE WHEN coalesce(c.outcome, i.outcome) = 'disputed' THEN 'from a blank page; a second marking that disagreed is no longer counted'
            ELSE coalesce(c.why, i.why) END AS why,
       i.mark AS first_mark, c.turn_no AS corrected_turn
  FROM answer_items i LEFT JOIN corrections c ON c.answer_no = i.answer_no AND c.item = i.item
   AND c.correction_no = (SELECT max(d.correction_no) FROM corrections d
                           WHERE d.answer_no = i.answer_no AND d.item = i.item);
