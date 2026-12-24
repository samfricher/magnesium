
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO meta VALUES('version', '10');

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
  closed_turn INTEGER REFERENCES turns(turn_no)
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
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','practised','helped','missed','test')),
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

CREATE TABLE threads(
  thread TEXT PRIMARY KEY,
  opened_ms INTEGER NOT NULL
);

CREATE TABLE corrections(
  correction_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  mark TEXT NOT NULL CHECK (mark IN ('right','partly','wrong','blank')),
  outcome TEXT NOT NULL CHECK (outcome IN ('pass','practised','helped','missed','test')),
  why TEXT NOT NULL,
  note TEXT,
  at_ms INTEGER NOT NULL,
  error TEXT CHECK (error IS NULL OR error IN ('slip','gap')),
  source TEXT CHECK (source IS NULL OR source IN ('closed','open','peeked'))
);
CREATE INDEX corrections_mark ON corrections(answer_no, item, correction_no);

CREATE TABLE disputes(
  dispute_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  item TEXT NOT NULL,
  at_ms INTEGER NOT NULL
);
CREATE INDEX disputes_mark ON disputes(answer_no, item);

CREATE TABLE sitting_ends(
  turn_no INTEGER PRIMARY KEY REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL
);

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

CREATE TABLE amendments(
  amendment_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  at_ms INTEGER NOT NULL,
  record_json TEXT NOT NULL CHECK (json_valid(record_json))
);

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
       coalesce(c.outcome, i.outcome) AS outcome,
       coalesce(c.why, i.why) AS why,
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
  at_ms INTEGER NOT NULL,
  no_checks INTEGER NOT NULL DEFAULT 0 CHECK (no_checks IN (0,1))
) STRICT;

CREATE TABLE standing_ends(
  standing_no INTEGER PRIMARY KEY REFERENCES standing(standing_no),
  at_ms INTEGER NOT NULL
) STRICT;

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

CREATE TABLE observation_strikes(
  strike_no INTEGER PRIMARY KEY,
  observation_no INTEGER NOT NULL REFERENCES observations(observation_no),
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX observation_strikes_row ON observation_strikes(observation_no, strike_no);

CREATE TABLE explained_as(
  turn_no INTEGER NOT NULL REFERENCES turns(turn_no),
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  form TEXT NOT NULL CHECK (length(trim(form)) > 0),
  PRIMARY KEY(turn_no, item)
) STRICT;
CREATE INDEX explained_as_item ON explained_as(item, turn_no);

CREATE TABLE explained_strikes(
  strike_no INTEGER PRIMARY KEY,
  turn_no INTEGER NOT NULL,
  item TEXT NOT NULL,
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL,
  FOREIGN KEY(turn_no, item) REFERENCES explained_as(turn_no, item)
) STRICT;
CREATE INDEX explained_strikes_row ON explained_strikes(turn_no, item, strike_no);

CREATE VIEW noticed AS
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

CREATE TABLE answer_strikes(
  strike_no INTEGER PRIMARY KEY,
  answer_no INTEGER NOT NULL REFERENCES answers(answer_no),
  struck INTEGER NOT NULL CHECK (struck IN (0,1)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX answer_strikes_answer ON answer_strikes(answer_no, strike_no);

CREATE TABLE task_words(
  task_no INTEGER PRIMARY KEY REFERENCES tasks(task_no),
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  at_ms INTEGER NOT NULL
) STRICT;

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

CREATE TABLE answer_checks(
  answer_no INTEGER PRIMARY KEY REFERENCES answers(answer_no),
  check_no INTEGER NOT NULL REFERENCES checks(check_no),
  given TEXT NOT NULL,
  verdict TEXT NOT NULL CHECK (verdict IN ('pass','fail','error')),
  expected TEXT,
  why TEXT,
  at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE item_moves(
  move_no INTEGER PRIMARY KEY,
  item TEXT NOT NULL CHECK (length(trim(item)) > 0),
  moved_to TEXT CHECK (moved_to IS NULL OR (length(trim(moved_to)) > 0 AND moved_to <> item)),
  at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX item_moves_item ON item_moves(item, move_no);

CREATE TABLE task_openings(
  task_no INTEGER NOT NULL REFERENCES tasks(task_no),
  opening_no INTEGER NOT NULL REFERENCES openings(opening_no),
  PRIMARY KEY(task_no, opening_no)
) STRICT;

CREATE TABLE messages(
  message_no INTEGER PRIMARY KEY,
  event_id TEXT NOT NULL UNIQUE,
  host_kind TEXT NOT NULL,
  host_thread_id TEXT NOT NULL,
  thread TEXT NOT NULL GENERATED ALWAYS AS (host_kind || ':' || host_thread_id) STORED,
  external_event_key TEXT NOT NULL,
  speaker TEXT NOT NULL CHECK (speaker IN ('learner','tutor','tool','source')),
  kind TEXT NOT NULL,
  origin TEXT NOT NULL CHECK (origin IN ('host_observed','model_reported')),
  text TEXT NOT NULL,
  metadata TEXT NOT NULL CHECK (json_valid(metadata)),
  occurred_ms INTEGER,
  captured_ms INTEGER NOT NULL,
  UNIQUE(host_kind, host_thread_id, external_event_key, kind)
) STRICT;
CREATE INDEX messages_thread ON messages(thread, message_no);

CREATE TRIGGER turns_written_once BEFORE UPDATE ON turns
WHEN OLD.reply_event IS NOT NULL OR NEW.turn_id IS NOT OLD.turn_id OR NEW.thread IS NOT OLD.thread
  OR NEW.target IS NOT OLD.target OR NEW.at_ms IS NOT OLD.at_ms OR NEW.day IS NOT OLD.day
  OR NEW.message IS NOT OLD.message OR NEW.learner_event IS NOT OLD.learner_event
  OR NEW.learner_reported IS NOT OLD.learner_reported OR NEW.record_json IS NOT OLD.record_json
BEGIN SELECT RAISE(ABORT, 'a turn is written once; only its reply is added'); END;

CREATE TRIGGER tasks_closed_only_once BEFORE UPDATE ON tasks
WHEN OLD.closed_turn IS NOT NULL OR NEW.turn_no IS NOT OLD.turn_no OR NEW.thread IS NOT OLD.thread
  OR NEW.ref IS NOT OLD.ref OR NEW.posed IS NOT OLD.posed
BEGIN SELECT RAISE(ABORT, 'a task is closed once and never changed'); END;
