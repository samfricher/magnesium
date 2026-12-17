CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE turns(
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
CREATE INDEX turns_thread ON turns(thread, turn_no);
CREATE TABLE touches(
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL,
  how TEXT NOT NULL CHECK (how IN ('explained','hinted','worked','read')),
  PRIMARY KEY(turn_no, item, how)
);
CREATE INDEX touches_item ON touches(item, turn_no);
CREATE TABLE tasks(
  task_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  thread TEXT NOT NULL,
  ref TEXT NOT NULL,
  posed TEXT NOT NULL CHECK (posed IN ('step_supplied','as_source','new_setting')),
  closed_turn INTEGER REFERENCES turns(turn_no),
  key TEXT CHECK (key IS NULL OR key IN ('computed','written'))
);
CREATE INDEX tasks_thread ON tasks(thread, task_no);
CREATE TABLE task_items(
  task_no INTEGER NOT NULL REFERENCES tasks(task_no),
  item TEXT NOT NULL,
  PRIMARY KEY(task_no, item)
);
CREATE INDEX task_items_item ON task_items(item);
CREATE TABLE answers(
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
CREATE TABLE answer_items(
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','awaiting_second','practised','helped','missed','disputed','test')),
  why TEXT NOT NULL,
  error TEXT CHECK (error IS NULL OR error IN ('slip','gap')),
  PRIMARY KEY(answer_no, item)
);
CREATE INDEX answer_items_item ON answer_items(item, answer_no);
CREATE TABLE notes(
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  text TEXT NOT NULL,
  PRIMARY KEY(answer_no, item)
);
CREATE TABLE choices(
  choice_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL,
  target TEXT,
  choice TEXT NOT NULL CHECK (choice IN ('set_aside','cut','back')),
  holds TEXT,
  at_ms INTEGER NOT NULL
);
CREATE INDEX choices_item ON choices(item, choice_no);
CREATE TABLE wishes(
  wish_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  wish TEXT NOT NULL CHECK (wish IN ('answers_only')),
  state INTEGER NOT NULL CHECK (state IN (0,1)),
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER turns_kept BEFORE DELETE ON turns
BEGIN SELECT RAISE(ABORT, 'the record keeps every turn'); END;
CREATE TRIGGER turns_written_once BEFORE UPDATE ON turns
WHEN OLD.reply_event IS NOT NULL OR NEW.turn_id IS NOT OLD.turn_id OR NEW.thread IS NOT OLD.thread
  OR NEW.target IS NOT OLD.target OR NEW.at_ms IS NOT OLD.at_ms OR NEW.day IS NOT OLD.day
  OR NEW.message IS NOT OLD.message OR NEW.learner_event IS NOT OLD.learner_event
  OR NEW.learner_reported IS NOT OLD.learner_reported OR NEW.record_json IS NOT OLD.record_json
BEGIN SELECT RAISE(ABORT, 'a turn is written once; only its reply is added'); END;
CREATE TRIGGER touches_kept BEFORE DELETE ON touches
BEGIN SELECT RAISE(ABORT, 'the record keeps every touch'); END;
CREATE TRIGGER touches_written_once BEFORE UPDATE ON touches
BEGIN SELECT RAISE(ABORT, 'a touch is written once'); END;
CREATE TRIGGER tasks_kept BEFORE DELETE ON tasks
BEGIN SELECT RAISE(ABORT, 'the record keeps every task'); END;
CREATE TRIGGER tasks_closed_only_once BEFORE UPDATE ON tasks
WHEN OLD.closed_turn IS NOT NULL OR NEW.turn_no IS NOT OLD.turn_no OR NEW.thread IS NOT OLD.thread
  OR NEW.ref IS NOT OLD.ref OR NEW.posed IS NOT OLD.posed OR NEW.key IS NOT OLD.key
BEGIN SELECT RAISE(ABORT, 'a task is closed once and never changed'); END;
CREATE TRIGGER task_items_kept BEFORE DELETE ON task_items
BEGIN SELECT RAISE(ABORT, 'the record keeps every task item'); END;
CREATE TRIGGER task_items_written_once BEFORE UPDATE ON task_items
BEGIN SELECT RAISE(ABORT, 'a task item is written once'); END;
CREATE TRIGGER answers_kept BEFORE DELETE ON answers
BEGIN SELECT RAISE(ABORT, 'the record keeps every answer'); END;
CREATE TRIGGER answers_written_once BEFORE UPDATE ON answers
BEGIN SELECT RAISE(ABORT, 'an answer is written once'); END;
CREATE TRIGGER answer_items_kept BEFORE DELETE ON answer_items
BEGIN SELECT RAISE(ABORT, 'the record keeps every mark'); END;
CREATE TRIGGER answer_items_written_once BEFORE UPDATE ON answer_items
BEGIN SELECT RAISE(ABORT, 'a mark is written once; a correction is added beside it'); END;
CREATE TRIGGER notes_kept BEFORE DELETE ON notes
BEGIN SELECT RAISE(ABORT, 'the record keeps every note'); END;
CREATE TRIGGER notes_written_once BEFORE UPDATE ON notes
BEGIN SELECT RAISE(ABORT, 'a note is written once'); END;
CREATE TRIGGER choices_kept BEFORE DELETE ON choices
BEGIN SELECT RAISE(ABORT, 'the record keeps every choice'); END;
CREATE TRIGGER choices_written_once BEFORE UPDATE ON choices
BEGIN SELECT RAISE(ABORT, 'a choice is written once'); END;
CREATE TRIGGER wishes_kept BEFORE DELETE ON wishes
BEGIN SELECT RAISE(ABORT, 'the record keeps every wish'); END;
CREATE TRIGGER wishes_written_once BEFORE UPDATE ON wishes
BEGIN SELECT RAISE(ABORT, 'a wish is written once'); END;
CREATE TABLE threads(
  thread TEXT PRIMARY KEY,
  opened_ms INTEGER NOT NULL
);
CREATE TRIGGER threads_kept BEFORE DELETE ON threads
BEGIN SELECT RAISE(ABORT, 'the record keeps every conversation'); END;
CREATE TRIGGER threads_written_once BEFORE UPDATE ON threads
BEGIN SELECT RAISE(ABORT, 'a conversation is opened once'); END;
CREATE TABLE corrections(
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
CREATE INDEX corrections_mark ON corrections(answer_no, item, correction_no);
CREATE TRIGGER corrections_kept BEFORE DELETE ON corrections
BEGIN SELECT RAISE(ABORT, 'the record keeps every correction'); END;
CREATE TRIGGER corrections_written_once BEFORE UPDATE ON corrections
BEGIN SELECT RAISE(ABORT, 'a correction is written once; a later one is added beside it'); END;
CREATE TABLE disputes(
  dispute_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  at_ms INTEGER NOT NULL
);
CREATE INDEX disputes_mark ON disputes(answer_no, item);
CREATE TRIGGER disputes_kept BEFORE DELETE ON disputes
BEGIN SELECT RAISE(ABORT, 'the record keeps every disputed mark'); END;
CREATE TRIGGER disputes_written_once BEFORE UPDATE ON disputes
BEGIN SELECT RAISE(ABORT, 'a disputed mark is written once'); END;
CREATE TABLE sitting_ends(
  turn_no INTEGER PRIMARY KEY REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER sitting_ends_kept BEFORE DELETE ON sitting_ends
BEGIN SELECT RAISE(ABORT, 'the record keeps every sitting end'); END;
CREATE TRIGGER sitting_ends_written_once BEFORE UPDATE ON sitting_ends
BEGIN SELECT RAISE(ABORT, 'a sitting end is written once'); END;
CREATE TABLE openings(
  opening_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  target TEXT,
  ref TEXT NOT NULL,
  items_json TEXT NOT NULL CHECK (json_valid(items_json) AND json_type(items_json) = 'array'),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  key TEXT NOT NULL CHECK (length(trim(key)) > 0),
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER openings_kept BEFORE DELETE ON openings
BEGIN SELECT RAISE(ABORT, 'the record keeps every opening task'); END;
CREATE TRIGGER openings_written_once BEFORE UPDATE ON openings
BEGIN SELECT RAISE(ABORT, 'an opening task is written once'); END;
CREATE TABLE amendments(
  amendment_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL,
  record_json TEXT NOT NULL CHECK (json_valid(record_json))
);
CREATE TRIGGER amendments_kept BEFORE DELETE ON amendments
BEGIN SELECT RAISE(ABORT, 'the record keeps every amendment'); END;
CREATE TRIGGER amendments_written_once BEFORE UPDATE ON amendments
BEGIN SELECT RAISE(ABORT, 'an amendment is written once'); END;
CREATE TABLE computes(
  receipt TEXT PRIMARY KEY,
  at_ms INTEGER NOT NULL
);
CREATE TRIGGER computes_kept BEFORE DELETE ON computes
BEGIN SELECT RAISE(ABORT, 'the record keeps every compute receipt'); END;
CREATE TRIGGER computes_written_once BEFORE UPDATE ON computes
BEGIN SELECT RAISE(ABORT, 'a compute receipt is written once'); END;
CREATE TABLE item_state_proj(
  item TEXT PRIMARY KEY,
  state TEXT NOT NULL CHECK (json_valid(state))
) STRICT, WITHOUT ROWID;
CREATE TABLE calibration_proj(
  item TEXT NOT NULL,
  confidence TEXT NOT NULL CHECK (confidence IN ('sure','unsure','guess')),
  answers INTEGER NOT NULL CHECK (answers > 0),
  right INTEGER NOT NULL CHECK (right BETWEEN 0 AND answers),
  PRIMARY KEY(item, confidence)
) STRICT, WITHOUT ROWID;
CREATE VIEW turn_kinds AS
SELECT t.turn_no AS turn_no, t.at_ms AS at_ms,
       CASE WHEN EXISTS(SELECT 1 FROM answers a WHERE a.turn_no = t.turn_no) THEN 'answer'
            ELSE coalesce(
              (SELECT json_extract(m.record_json, '$.message') FROM amendments m
                WHERE m.turn_no = t.turn_no AND json_extract(m.record_json, '$.message') IS NOT NULL
                ORDER BY m.amendment_no DESC LIMIT 1),
              t.message) END AS message
  FROM turns t;
CREATE VIEW marks AS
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
CREATE TABLE standing(
  standing_no INTEGER PRIMARY KEY,
  turn_no INTEGER REFERENCES turns(turn_no),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER standing_kept BEFORE DELETE ON standing
BEGIN SELECT RAISE(ABORT, 'the record keeps every standing request'); END;
CREATE TRIGGER standing_written_once BEFORE UPDATE ON standing
BEGIN SELECT RAISE(ABORT, 'a standing request is written once'); END;
CREATE TABLE standing_ends(
  standing_no INTEGER PRIMARY KEY REFERENCES standing(standing_no),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER standing_ends_kept BEFORE DELETE ON standing_ends
BEGIN SELECT RAISE(ABORT, 'the record keeps when a standing request ended'); END;
CREATE TRIGGER standing_ends_written_once BEFORE UPDATE ON standing_ends
BEGIN SELECT RAISE(ABORT, 'the end of a standing request is written once'); END;
CREATE TABLE observations(
  observation_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  answer_no INTEGER REFERENCES answers(answer_no),
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  kind TEXT NOT NULL CHECK (kind IN ('gap','used')),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL,
  UNIQUE(turn_no, item)
) STRICT;
CREATE INDEX observations_item ON observations(item, observation_no);
CREATE TRIGGER observations_kept BEFORE DELETE ON observations
BEGIN SELECT RAISE(ABORT, 'the record keeps every observation'); END;
CREATE TRIGGER observations_written_once BEFORE UPDATE ON observations
BEGIN SELECT RAISE(ABORT, 'an observation is written once'); END;
CREATE TABLE observation_strikes(
  strike_no INTEGER PRIMARY KEY,
  observation_no INTEGER NOT NULL REFERENCES observations(observation_no),
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX observation_strikes_row ON observation_strikes(observation_no, strike_no);
CREATE TRIGGER observation_strikes_kept BEFORE DELETE ON observation_strikes
BEGIN SELECT RAISE(ABORT, 'the record keeps every strike'); END;
CREATE TRIGGER observation_strikes_written_once BEFORE UPDATE ON observation_strikes
BEGIN SELECT RAISE(ABORT, 'a strike is written once'); END;
CREATE TABLE explained_as(
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  form TEXT NOT NULL CHECK (length(trim(form)) > 0),
  PRIMARY KEY(turn_no, item)
) STRICT;
CREATE INDEX explained_as_item ON explained_as(item, turn_no);
CREATE TRIGGER explained_as_kept BEFORE DELETE ON explained_as
BEGIN SELECT RAISE(ABORT, 'the record keeps the form of every explanation'); END;
CREATE TRIGGER explained_as_written_once BEFORE UPDATE ON explained_as
BEGIN SELECT RAISE(ABORT, 'the form of an explanation is written once'); END;
CREATE TABLE explained_strikes(
  strike_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL,
  item TEXT NOT NULL,
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL,
  FOREIGN KEY(turn_no, item) REFERENCES explained_as(turn_no, item)
) STRICT;
CREATE INDEX explained_strikes_row ON explained_strikes(turn_no, item, strike_no);
CREATE TRIGGER explained_strikes_kept BEFORE DELETE ON explained_strikes
BEGIN SELECT RAISE(ABORT, 'the record keeps every strike'); END;
CREATE TRIGGER explained_strikes_written_once BEFORE UPDATE ON explained_strikes
BEGIN SELECT RAISE(ABORT, 'a strike is written once'); END;
CREATE VIEW noticed AS
  SELECT o.turn_no, o.item, o.kind AS saw, o.text AS words, o.at_ms
    FROM observations o
   WHERE coalesce((SELECT s.struck FROM observation_strikes s
                    WHERE s.observation_no = o.observation_no ORDER BY s.strike_no DESC LIMIT 1), 0) = 0
  UNION ALL
  SELECT e.turn_no, e.item, 'explained', e.form, t.at_ms
    FROM explained_as e JOIN turns t ON t.turn_no = e.turn_no
   WHERE coalesce((SELECT s.struck FROM explained_strikes s
                    WHERE s.turn_no = e.turn_no AND s.item = e.item ORDER BY s.strike_no DESC LIMIT 1), 0) = 0;
CREATE TABLE answer_strikes(
  strike_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX answer_strikes_answer ON answer_strikes(answer_no, strike_no);
CREATE TRIGGER answer_strikes_kept BEFORE DELETE ON answer_strikes
BEGIN SELECT RAISE(ABORT, 'the record keeps every strike'); END;
CREATE TRIGGER answer_strikes_written_once BEFORE UPDATE ON answer_strikes
BEGIN SELECT RAISE(ABORT, 'a strike is written once'); END;
CREATE TABLE earlier_answers(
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
CREATE INDEX earlier_answers_when ON earlier_answers(answered_ms, answer);
CREATE TRIGGER earlier_answers_kept BEFORE DELETE ON earlier_answers
BEGIN SELECT RAISE(ABORT, 'the record keeps every earlier answer'); END;
CREATE TRIGGER earlier_answers_written_once BEFORE UPDATE ON earlier_answers
BEGIN SELECT RAISE(ABORT, 'an earlier answer is written once'); END;
CREATE TABLE earlier_corrections(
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
CREATE INDEX earlier_corrections_answer ON earlier_corrections(answer, correction_no);
CREATE TRIGGER earlier_corrections_kept BEFORE DELETE ON earlier_corrections
BEGIN SELECT RAISE(ABORT, 'the record keeps every correction of an earlier answer'); END;
CREATE TRIGGER earlier_corrections_written_once BEFORE UPDATE ON earlier_corrections
BEGIN SELECT RAISE(ABORT, 'a correction of an earlier answer is written once; a later one is added beside it'); END;
CREATE TABLE task_words(
  task_no INTEGER PRIMARY KEY REFERENCES tasks(task_no),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER task_words_kept BEFORE DELETE ON task_words
BEGIN SELECT RAISE(ABORT, 'the record keeps every task as it was posed'); END;
CREATE TRIGGER task_words_written_once BEFORE UPDATE ON task_words
BEGIN SELECT RAISE(ABORT, 'a task''s words are written once'); END;
CREATE TABLE checks(
  check_no INTEGER PRIMARY KEY,
  task_no INTEGER UNIQUE REFERENCES tasks(task_no),
  opening_no INTEGER UNIQUE REFERENCES openings(opening_no),
  kind TEXT NOT NULL CHECK (kind IN ('expr','script')),
  source TEXT NOT NULL CHECK (length(trim(source)) > 0),
  expected TEXT NOT NULL,
  at_ms INTEGER NOT NULL,
  CHECK ((task_no IS NULL) <> (opening_no IS NULL))
) STRICT;
CREATE TRIGGER checks_kept BEFORE DELETE ON checks
BEGIN SELECT RAISE(ABORT, 'the record keeps every check written before a task was posed'); END;
CREATE TRIGGER checks_written_once BEFORE UPDATE ON checks
BEGIN SELECT RAISE(ABORT, 'a check is written once, before its task is answered'); END;
CREATE TABLE answer_checks(
  answer_no INTEGER PRIMARY KEY REFERENCES answers(answer_no),
  check_no INTEGER NOT NULL REFERENCES checks(check_no),
  given TEXT NOT NULL,
  verdict TEXT NOT NULL CHECK (verdict IN ('pass','fail','error')),
  expected TEXT,
  why TEXT,
  at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER answer_checks_kept BEFORE DELETE ON answer_checks
BEGIN SELECT RAISE(ABORT, 'the record keeps every check''s verdict'); END;
CREATE TRIGGER answer_checks_written_once BEFORE UPDATE ON answer_checks
BEGIN SELECT RAISE(ABORT, 'a check''s verdict is written once'); END;
CREATE TABLE second_opinions(
  opinion_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  dispute_no INTEGER REFERENCES disputes(dispute_no),
  verdict TEXT NOT NULL CHECK (verdict IN ('right','partly','wrong','unclear')),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX second_opinions_answer ON second_opinions(answer_no, opinion_no);
CREATE TRIGGER second_opinions_kept BEFORE DELETE ON second_opinions
BEGIN SELECT RAISE(ABORT, 'the record keeps every second marking'); END;
CREATE TRIGGER second_opinions_written_once BEFORE UPDATE ON second_opinions
BEGIN SELECT RAISE(ABORT, 'a second marking is written once'); END;
CREATE TABLE item_moves(
  move_no INTEGER PRIMARY KEY,
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  moved_to TEXT CHECK (moved_to IS NULL OR (length(trim(moved_to)) > 0 AND moved_to <> item)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX item_moves_item ON item_moves(item, move_no);
CREATE TRIGGER item_moves_kept BEFORE DELETE ON item_moves
BEGIN SELECT RAISE(ABORT, 'the record keeps every item move'); END;
CREATE TRIGGER item_moves_written_once BEFORE UPDATE ON item_moves
BEGIN SELECT RAISE(ABORT, 'an item move is written once'); END;
CREATE TABLE task_openings(
  task_no INTEGER NOT NULL REFERENCES tasks(task_no),
  opening_no INTEGER NOT NULL REFERENCES openings(opening_no),
  PRIMARY KEY(task_no, opening_no)
) STRICT;
CREATE TRIGGER task_openings_kept BEFORE DELETE ON task_openings
BEGIN SELECT RAISE(ABORT, 'the record keeps which written task each task asks'); END;
CREATE TRIGGER task_openings_written_once BEFORE UPDATE ON task_openings
BEGIN SELECT RAISE(ABORT, 'which written task a task asks is written once'); END;
INSERT OR IGNORE INTO meta VALUES('version', '9');
