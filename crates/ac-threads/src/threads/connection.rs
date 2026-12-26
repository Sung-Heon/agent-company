use super::{Result, types::Command};
use rusqlite::Connection as Database;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

pub const ORIGIN: &str = "connect";

pub const INDEXES: &str =
    "CREATE INDEX IF NOT EXISTS workspace_connects ON workspace_requests(sequence)
     WHERE json_extract(receipt,'$.origin')='connect';
     CREATE INDEX IF NOT EXISTS workspace_reroutes
     ON workspace_requests(json_extract(request,'$.command.thread'),sequence)
     WHERE json_extract(request,'$.command.operation') IN ('assign','return_thread');";

pub struct Connection {
    pub session: String,
    pub thread: String,
    pub since: String,
    pub until: Option<String>,
}

const FILL: &str = "CREATE TEMP TABLE IF NOT EXISTS connections(
        sequence INTEGER PRIMARY KEY,session TEXT,thread TEXT,since TEXT);
    DELETE FROM connections;
    INSERT INTO connections SELECT sequence,json_extract(request,'$.command.session'),
           json_extract(request,'$.command.thread'),json_extract(receipt,'$.recorded_at')
    FROM workspace_requests WHERE json_extract(receipt,'$.origin')='connect'";

pub fn fill(db: &Database) -> Result<()> {
    Ok(db.execute_batch(FILL)?)
}

pub fn all(db: &Database) -> Result<Vec<Connection>> {
    fill(db)?;
    Ok(db
        .prepare(
            "SELECT session,thread,since,
                    (SELECT json_extract(e.receipt,'$.recorded_at') FROM workspace_requests e
                     WHERE json_extract(e.request,'$.command.operation') IN ('assign','return_thread')
                     AND json_extract(e.request,'$.command.thread')=c.thread
                     AND e.sequence>c.sequence ORDER BY e.sequence LIMIT 1)
             FROM connections c ORDER BY sequence",
        )?
        .query_map([], |row| {
            Ok(Connection {
                session: row.get(0)?,
                thread: row.get(1)?,
                since: row.get(2)?,
                until: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn live(db: &Database) -> Result<Vec<Connection>> {
    let mut all = all(db)?;
    all.retain(|one| one.until.is_none());
    Ok(all)
}

static ROUTES: RwLock<()> = RwLock::new(());

pub fn routes_held_while_typing() -> RwLockReadGuard<'static, ()> {
    ROUTES.read().unwrap_or_else(|error| error.into_inner())
}

pub fn routes_free_of_typing(command: &Command) -> Option<RwLockWriteGuard<'static, ()>> {
    matches!(
        command,
        Command::Assign { .. }
            | Command::ReturnThread { .. }
            | Command::Take { .. }
            | Command::Bind { .. }
            | Command::RevokeCommission { .. }
    )
    .then(|| ROUTES.write().unwrap_or_else(|error| error.into_inner()))
}
