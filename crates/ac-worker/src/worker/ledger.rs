use super::{Result, generated, this_machine::now_ms};
use crate::storage;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path};

const FILE: &str = "worker-resume.sqlite";

pub(super) fn write(store: &Path) -> Result<Connection> {
    let db = storage::database(&store.join(FILE))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS attempts(task TEXT PRIMARY KEY,report TEXT NOT NULL,trigger TEXT NOT NULL,last TEXT NOT NULL,count INTEGER NOT NULL) STRICT;
         CREATE TABLE IF NOT EXISTS peer_starts(name TEXT PRIMARY KEY, task TEXT NOT NULL, host TEXT NOT NULL, expected TEXT NOT NULL, generation INTEGER NOT NULL, reserved_at INTEGER NOT NULL, agent TEXT, state TEXT NOT NULL CHECK(state IN ('reserved','registered','finished'))) STRICT;
         CREATE TABLE IF NOT EXISTS seat_starts(name TEXT PRIMARY KEY, task TEXT NOT NULL, started_at INTEGER NOT NULL, state TEXT NOT NULL DEFAULT 'confirmed') STRICT;
         CREATE TABLE IF NOT EXISTS seat_state(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;",
    )?;
    Ok(db)
}

fn read(store: &Path) -> Result<Option<Connection>> {
    let path = store.join(FILE);
    if !path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(storage::read_database(&path)?))
}

pub(super) fn peers(store: &Path, wait: bool) -> Result<Option<Connection>> {
    let Some(db) = read(store)? else {
        return Ok(None);
    };
    if !wait {
        db.busy_timeout(std::time::Duration::ZERO)?;
    }
    let table: Option<i64> = db
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='peer_starts'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(table.map(|_| db))
}

pub(super) fn tag(store: &Path) -> Option<[Option<String>; 3]> {
    let db = read(store).ok()??;
    Some(
        [
            "SELECT json_group_array(json_array(task,report,trigger,last,count) ORDER BY task) FROM attempts",
            "SELECT json_group_array(json_array(name,task,host,generation,state) ORDER BY name) FROM peer_starts",
            "SELECT json_group_array(json_array(name,task) ORDER BY name) FROM seat_starts WHERE state='confirmed'",
        ]
        .map(|sql| db.query_row(sql, [], |r| r.get(0)).ok()),
    )
}

pub(super) fn confirmed(store: &Path) -> Option<HashSet<(String, String)>> {
    let db = read(store).ok()??;
    let mut rows = db
        .prepare("SELECT name,task FROM seat_starts WHERE state='confirmed'")
        .ok()?;
    rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()?
        .collect::<rusqlite::Result<_>>()
        .ok()
}

/// One reservation of a ready task for a peer, open until that host finishes it.
pub(super) struct Reservation {
    pub name: String,
    pub task: String,
    pub host: String,
    pub expected: Value,
    pub generation: i64,
    pub reserved_at: i64,
    pub agent: Option<String>,
    pub state: String,
}

const COLUMNS: &str =
    "SELECT name,task,host,expected,generation,reserved_at,agent,state FROM peer_starts";

fn parsed(row: &rusqlite::Row) -> rusqlite::Result<Reservation> {
    let expected: String = row.get(3)?;
    Ok(Reservation {
        name: row.get(0)?,
        task: row.get(1)?,
        host: row.get(2)?,
        expected: serde_json::from_str(&expected).unwrap_or(Value::Null),
        generation: row.get(4)?,
        reserved_at: row.get(5)?,
        agent: row.get(6)?,
        state: row.get(7)?,
    })
}

pub(super) fn reservations(store: &Path) -> Result<Vec<Reservation>> {
    let Some(db) = peers(store, true)? else {
        return Ok(Vec::new());
    };
    let mut statement = db.prepare(COLUMNS)?;
    let rows = statement.query_map([], parsed)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Reservations not yet finished. A ledger that exists but cannot be read stops every starter.
pub(super) fn open(store: &Path) -> Result<Vec<Reservation>> {
    let mut rows = reservations(store)?;
    rows.retain(|row| row.state != "finished");
    Ok(rows)
}

pub(super) fn named_row(db: &Connection, name: &str) -> Result<Option<Reservation>> {
    Ok(db
        .query_row(&format!("{COLUMNS} WHERE name=?1"), [name], parsed)
        .optional()?)
}

pub(super) fn reservation(root: &Path, name: &str) -> Result<Option<Reservation>> {
    let Some(db) = peers(root, true)? else {
        return Ok(None);
    };
    named_row(&db, name)
}

/// Keeps, where the reach reading shows it, how HOST's latest request ended (`request`) or the
/// latest read the controller refused a worker HOST started (`refusal`). Each has its own row,
/// since a tick that is refused for one worker goes on to ask successfully for work.
pub(super) fn note(
    root: &Path,
    host: &str,
    kind: &str,
    problem: Option<&str>,
    reply: Option<&Value>,
) {
    let mut value = json!({"at":now_ms(),"ok":problem.is_none(),"problem":problem});
    if let Some(reply) = reply {
        for key in ["act", "reason", "task", "name"] {
            if let Some(field) = reply.get(key) {
                value[key] = field.clone();
            }
        }
    }
    let value = value.to_string();
    let _ = write(root).and_then(|db| {
        db.execute("INSERT INTO seat_state(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![format!("peer_{kind}_{host}"), value])?;
        Ok(())
    });
}

pub(super) fn noted(store: &Path, host: &str, kind: &str) -> Option<Value> {
    let text: String = read(store)
        .ok()??
        .query_row(
            "SELECT value FROM seat_state WHERE key=?1",
            [format!("peer_{kind}_{host}")],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&text).ok()
}

pub(super) const AUTOMATIC: &str = "ar-";

pub fn prefix(task: &str) -> String {
    format!("{AUTOMATIC}{}-", &storage::digest(task.as_bytes())[..16])
}

pub(super) fn next_attempt(
    db: &rusqlite::Connection,
    task: &str,
    report: &str,
    trigger: &str,
) -> Result<Option<(u64, u64)>> {
    let previous: Option<(String, String, String, i64)> = db
        .query_row(
            "SELECT report,trigger,last,count FROM attempts WHERE task=?1",
            [task],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let same = previous
        .as_ref()
        .is_some_and(|(r, t, _, _)| r == report && t == trigger);
    let count = u64::try_from(previous.as_ref().map_or(0, |(_, _, _, count)| *count))?;
    if !generated::retry_allowed(same, count) {
        return Ok(None);
    }
    let last = previous
        .as_ref()
        .map(|(_, _, last, _)| last.parse::<u64>())
        .transpose()?
        .unwrap_or(0);
    Ok(Some((last, if same { count + 1 } else { 1 })))
}

/// Reserve a monotonically numbered name before making any external request. The store keeps one
/// row per task: an interrupted launch consumes an attempt, and a changed basis resets the cap.
pub(crate) fn reserve(
    store: &Path,
    task: &str,
    report: &str,
    trigger: &str,
    generation: u64,
    sessions: &Value,
) -> Result<Option<String>> {
    let mut db = write(store)?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let Some((last, next_count)) = next_attempt(&tx, task, report, trigger)? else {
        return Ok(None);
    };
    let prefix = prefix(task);
    let registered = sessions
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str())
        .filter_map(|name| {
            name.strip_prefix(&prefix)
                .and_then(|suffix| suffix.parse::<u64>().ok())
        })
        .max()
        .unwrap_or(0);
    let number = generation
        .max(last)
        .max(registered)
        .checked_add(1)
        .ok_or("Worker attempt numbers exhausted")?;
    tx.execute("INSERT INTO attempts(task,report,trigger,last,count) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(task) DO UPDATE SET report=excluded.report,trigger=excluded.trigger,last=excluded.last,count=excluded.count", params![task,report,trigger,number.to_string(),i64::try_from(next_count)?])?;
    tx.commit()?;
    Ok(Some(format!("{prefix}{number}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_are_durable_bounded_and_advance_past_registered_names() {
        let dir = tempfile::tempdir().unwrap();
        let task = "sample-task";
        let prefix = prefix(task);
        let sessions = json!([{"id":format!("{prefix}9")}]);
        assert_eq!(
            reserve(dir.path(), task, "report", "message", 1, &sessions).unwrap(),
            Some(format!("{prefix}10"))
        );
        assert_eq!(
            reserve(dir.path(), task, "report", "message", 1, &sessions).unwrap(),
            Some(format!("{prefix}11"))
        );
        assert_eq!(
            reserve(dir.path(), task, "report", "message", 1, &sessions).unwrap(),
            None
        );
        let name = reserve(dir.path(), task, "report", "new-message", 1, &sessions)
            .unwrap()
            .unwrap();
        assert_eq!(name, format!("{prefix}12"));
    }
}
