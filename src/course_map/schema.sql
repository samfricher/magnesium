PRAGMA foreign_keys = OFF;
CREATE TABLE IF NOT EXISTS meta(
    revision INTEGER NOT NULL
) STRICT;
INSERT INTO meta(revision) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM meta);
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
