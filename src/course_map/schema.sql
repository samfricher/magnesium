PRAGMA foreign_keys = OFF;
CREATE TABLE IF NOT EXISTS meta(
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    revision INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS files(
    code TEXT PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    content_sha256 TEXT,
    anchor_kind TEXT,
    readable INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS items(
    id TEXT PRIMARY KEY,
    file TEXT,
    parent TEXT,
    kind TEXT NOT NULL,
    origin TEXT NOT NULL,
    title TEXT NOT NULL,
    ref TEXT,
    knowledge_type TEXT,
    note TEXT,
    anchor_start INTEGER,
    anchor_end INTEGER,
    position INTEGER NOT NULL,
    content_sha256 TEXT,
    marks REAL
) STRICT;
CREATE TABLE IF NOT EXISTS uses(
    item TEXT NOT NULL,
    uses TEXT NOT NULL,
    PRIMARY KEY(item, uses)
) STRICT;
CREATE TABLE IF NOT EXISTS confusable_with(
    a TEXT NOT NULL,
    b TEXT NOT NULL,
    PRIMARY KEY(a, b)
) STRICT;
CREATE TABLE IF NOT EXISTS traces(
    question TEXT NOT NULL,
    source TEXT NOT NULL,
    changed TEXT NOT NULL,
    PRIMARY KEY(question, source)
) STRICT;
CREATE TABLE IF NOT EXISTS takes(
    task TEXT PRIMARY KEY,
    minutes INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS retired(
    id TEXT PRIMARY KEY
) STRICT;
CREATE TABLE IF NOT EXISTS targets(
    slug TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    at TEXT,
    hours REAL,
    length_minutes INTEGER,
    goal TEXT,
    aids TEXT,
    words TEXT NOT NULL,
    sessions TEXT NOT NULL,
    forecast TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS study_rules(
    rule_no INTEGER PRIMARY KEY,
    target TEXT NOT NULL,
    rule TEXT NOT NULL,
    at_ms INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS scope(
    target TEXT NOT NULL,
    ref TEXT NOT NULL,
    state TEXT NOT NULL,
    position INTEGER NOT NULL,
    reason TEXT,
    confirmed INTEGER NOT NULL,
    PRIMARY KEY(target, ref)
) STRICT;
CREATE TABLE IF NOT EXISTS blocks(
    target TEXT NOT NULL,
    n INTEGER NOT NULL,
    title TEXT NOT NULL,
    sections TEXT NOT NULL,
    tasks TEXT NOT NULL,
    minutes INTEGER,
    opens_with TEXT,
    note TEXT,
    done TEXT,
    spent INTEGER,
    PRIMARY KEY(target, n)
) STRICT;
CREATE TABLE IF NOT EXISTS carried(
    target TEXT NOT NULL,
    idea TEXT NOT NULL,
    by_item TEXT NOT NULL,
    reserve TEXT,
    PRIMARY KEY(target, idea)
) STRICT;
CREATE TABLE IF NOT EXISTS planned(
    target TEXT NOT NULL,
    task TEXT NOT NULL,
    planned_ms INTEGER NOT NULL,
    PRIMARY KEY(target, task)
) STRICT;
CREATE TABLE IF NOT EXISTS schedules(
    target TEXT PRIMARY KEY,
    written_ms INTEGER NOT NULL,
    replan_asked_ms INTEGER
) STRICT;
CREATE TABLE IF NOT EXISTS rolled(
    target TEXT NOT NULL,
    task TEXT NOT NULL,
    from_block TEXT NOT NULL,
    closed TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY(target, task)
) STRICT;
CREATE TABLE IF NOT EXISTS left_out(
    target TEXT NOT NULL,
    item TEXT NOT NULL,
    what TEXT NOT NULL,
    from_block TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY(target, item)
) STRICT;
CREATE TABLE IF NOT EXISTS pages(
    path TEXT PRIMARY KEY,
    sha256 TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS fact_history(
    fact_no INTEGER PRIMARY KEY,
    target TEXT NOT NULL,
    fact TEXT NOT NULL,
    value TEXT,
    valid_from_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS fact_history_by_fact ON fact_history(target, fact, fact_no);
CREATE VIEW IF NOT EXISTS facts_now AS
SELECT slug AS target, 'label' AS fact, label AS value FROM targets
UNION ALL SELECT slug, 'at', at FROM targets WHERE at IS NOT NULL
UNION ALL SELECT slug, 'hours', format('%g', hours) FROM targets WHERE hours IS NOT NULL
UNION ALL SELECT slug, 'length_minutes', CAST(length_minutes AS TEXT) FROM targets WHERE length_minutes IS NOT NULL
UNION ALL SELECT slug, 'goal', goal FROM targets WHERE goal IS NOT NULL
UNION ALL SELECT slug, 'aids', aids FROM targets WHERE aids IS NOT NULL
UNION ALL SELECT target, 'scope:' || ref,
                 CASE state WHEN 'cut' THEN 'cut: ' || coalesce(reason, '') ELSE 'in' END FROM scope;
CREATE VIEW IF NOT EXISTS facts_valid AS
SELECT fact_no, target, fact, value, valid_from_ms,
       lead(valid_from_ms) OVER (PARTITION BY target, fact ORDER BY fact_no) AS valid_until_ms
  FROM fact_history;
INSERT OR IGNORE INTO meta(singleton, revision) VALUES (1, 0);
