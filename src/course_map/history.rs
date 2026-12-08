use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::store::fail;

pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS fact_history(
    fact_no INTEGER PRIMARY KEY,
    target TEXT NOT NULL,
    fact TEXT NOT NULL CHECK (length(trim(fact)) > 0),
    value TEXT,
    valid_from_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS fact_history_by_fact ON fact_history(target, fact, fact_no);
CREATE TRIGGER IF NOT EXISTS fact_history_kept BEFORE DELETE ON fact_history
BEGIN SELECT RAISE(ABORT, 'the course map keeps every value a fact has had'); END;
CREATE TRIGGER IF NOT EXISTS fact_history_written_once BEFORE UPDATE ON fact_history
BEGIN SELECT RAISE(ABORT, 'a value a fact had is written once; a later one is added after it'); END;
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
"#;

pub(crate) const FOLDER: &str = "";
pub(crate) const ROLLOVER: &str = "rollover_hour";
const EARLIER_SHOWN: usize = 6;

pub(crate) fn keep(conn: &Connection, now_ms: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO fact_history(target, fact, value, valid_from_ms)
         SELECT n.target, n.fact, n.value, ?1 FROM facts_now n
          WHERE n.value IS NOT (SELECT h.value FROM fact_history h
                                 WHERE h.target = n.target AND h.fact = n.fact
                                 ORDER BY h.fact_no DESC LIMIT 1)",
        [now_ms],
    )
    .map_err(fail)?;
    conn.execute(
        "INSERT INTO fact_history(target, fact, value, valid_from_ms)
         SELECT h.target, h.fact, NULL, ?1 FROM fact_history h
          WHERE h.value IS NOT NULL AND NOT (h.target = ?2 AND h.fact = ?3)
            AND h.fact_no = (SELECT max(x.fact_no) FROM fact_history x
                              WHERE x.target = h.target AND x.fact = h.fact)
            AND NOT EXISTS (SELECT 1 FROM facts_now n WHERE n.target = h.target AND n.fact = h.fact)",
        params![now_ms, FOLDER, ROLLOVER],
    )
    .map_err(fail)?;
    Ok(())
}

pub(crate) fn keep_rollover(conn: &Connection, hour: u8, now_ms: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO fact_history(target, fact, value, valid_from_ms)
         SELECT ?1, ?2, ?3, ?4
          WHERE ?3 IS NOT (SELECT h.value FROM fact_history h WHERE h.target = ?1 AND h.fact = ?2
                            ORDER BY h.fact_no DESC LIMIT 1)",
        params![FOLDER, ROLLOVER, hour.to_string(), now_ms],
    )
    .map(drop)
    .map_err(fail)
}

fn day(ms: i64) -> String {
    crate::sittings::local_day(ms).to_string()
}

type Span = (String, String, Option<String>, i64, Option<i64>);

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Span> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

pub(crate) fn as_of(conn: &Connection, at_ms: i64) -> Result<Vec<Value>, String> {
    let mut statement = conn
        .prepare(
            "SELECT target, fact, value, valid_from_ms, valid_until_ms FROM facts_valid
              WHERE value IS NOT NULL AND valid_from_ms <= ?1
                AND (valid_until_ms IS NULL OR ?1 < valid_until_ms)
              ORDER BY target, fact",
        )
        .map_err(fail)?;
    let found = statement
        .query_map([at_ms], row)
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    Ok(found
        .into_iter()
        .map(|(target, fact, value, from, until)| {
            json!({"target": target, "fact": fact, "value": value,
                   "from": day(from), "until": until.map(day),
                   "valid_from_ms": from, "valid_until_ms": until})
        })
        .collect())
}

pub(crate) fn earlier_values(conn: &Connection, target: &str) -> Vec<Value> {
    let Ok(mut statement) = conn.prepare(
        "SELECT target, fact, value, valid_from_ms, valid_until_ms FROM facts_valid
          WHERE target = ?1 AND value IS NOT NULL AND valid_until_ms IS NOT NULL
          ORDER BY fact_no DESC LIMIT ?2",
    ) else {
        return Vec::new();
    };
    statement
        .query_map(params![target, EARLIER_SHOWN as i64], row)
        .map(|found| {
            found
                .filter_map(Result::ok)
                .map(|(_, fact, value, from, until)| {
                    json!({"fact": fact, "was": value, "from": day(from),
                           "until": until.map(day)})
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn changed_since(conn: &Connection, since_ms: i64) -> Vec<Value> {
    let Ok(mut statement) = conn.prepare(
        "WITH held AS (SELECT * FROM facts_valid),
              heard AS (SELECT target, fact, min(fact_no) AS fact_no FROM held
                         WHERE value IS NOT NULL AND valid_until_ms > ?1
                         GROUP BY target, fact)
         SELECT o.target, o.fact, o.value, n.valid_from_ms, n.value
           FROM heard h
           JOIN held o ON o.fact_no = h.fact_no
           JOIN held n ON n.target = o.target AND n.fact = o.fact AND n.valid_until_ms IS NULL
          WHERE n.value IS NOT o.value
          ORDER BY o.target, o.fact",
    ) else {
        return Vec::new();
    };
    statement
        .query_map([since_ms], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })
        .map(|found| {
            found
                .filter_map(Result::ok)
                .map(|(target, fact, was, began, now)| {
                    json!({"target": target, "fact": fact, "was": was,
                           "changed": day(began), "now": now})
                })
                .collect()
        })
        .unwrap_or_default()
}
