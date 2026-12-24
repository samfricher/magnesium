use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::day;
use super::store::fail;
use crate::sql::Sql;

pub(crate) const FOLDER: &str = "";
const ROLLOVER: &str = "rollover_hour";
const EARLIER_SHOWN: usize = 6;

pub(crate) fn keep(conn: &Connection, rollover: u8, now_ms: i64) -> Result<(), String> {
    let mut statement = conn
        .prepare(
            "WITH now AS (SELECT target, fact, value FROM facts_now
                          UNION ALL SELECT ?1, ?2, ?3),
                  held AS (SELECT target, fact, value FROM facts_valid
                            WHERE valid_until_ms IS NULL)
             INSERT INTO fact_history(target, fact, value, valid_from_ms)
             SELECT n.target, n.fact, n.value, ?4
               FROM now n LEFT JOIN held h USING (target, fact)
              WHERE n.value IS NOT h.value
             UNION ALL
             SELECT h.target, h.fact, NULL, ?4 FROM held h
              WHERE h.value IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM now n
                                 WHERE n.target = h.target AND n.fact = h.fact)",
        )
        .map_err(fail)?;
    statement
        .execute(params![FOLDER, ROLLOVER, rollover.to_string(), now_ms])
        .map(drop)
        .map_err(fail)
}

type Span = (String, String, String, i64, Option<i64>);

pub(crate) fn as_of(conn: &Connection, at_ms: i64) -> Result<Vec<Value>, String> {
    let sql = "SELECT target, fact, value, valid_from_ms, valid_until_ms FROM facts_valid
                WHERE value IS NOT NULL AND valid_from_ms <= ?1
                  AND (valid_until_ms IS NULL OR ?1 < valid_until_ms)
                ORDER BY target, fact";
    let found: Vec<Span> = conn.rows(sql, [at_ms]).map_err(fail)?;
    let told = |(target, fact, value, from, until): Span| {
        json!({"target": target, "fact": fact, "value": value,
               "from": day(from), "until": until.map(day),
               "valid_from_ms": from, "valid_until_ms": until})
    };
    Ok(found.into_iter().map(told).collect())
}

pub(crate) fn earlier_values(conn: &Connection, target: &str) -> Vec<Value> {
    let sql = "SELECT target, fact, value, valid_from_ms, valid_until_ms FROM facts_valid
                WHERE target = ?1 AND value IS NOT NULL AND valid_until_ms IS NOT NULL
                ORDER BY fact_no DESC LIMIT ?2";
    let found: Vec<Span> = conn
        .rows(sql, params![target, EARLIER_SHOWN as i64])
        .unwrap_or_default();
    let told = |(_, fact, value, from, until): Span| json!({"fact": fact, "was": value, "from": day(from), "until": until.map(day)});
    found.into_iter().map(told).collect()
}

pub(crate) fn changed_since(conn: &Connection, since_ms: i64) -> Vec<Value> {
    type Change = (String, String, String, i64, Option<String>);
    let sql = "WITH held AS (SELECT * FROM facts_valid),
                    heard AS (SELECT target, fact, min(fact_no) AS fact_no FROM held
                               WHERE value IS NOT NULL AND valid_until_ms > ?1
                               GROUP BY target, fact)
               SELECT o.target, o.fact, o.value, n.valid_from_ms, n.value
                 FROM heard h
                 JOIN held o ON o.fact_no = h.fact_no
                 JOIN held n ON n.target = o.target AND n.fact = o.fact AND n.valid_until_ms IS NULL
                WHERE n.value IS NOT o.value
                ORDER BY o.target, o.fact";
    let found: Vec<Change> = conn.rows(sql, [since_ms]).unwrap_or_default();
    let told = |(target, fact, was, began, now): Change| json!({"target": target, "fact": fact, "was": was, "changed": day(began), "now": now});
    found.into_iter().map(told).collect()
}
