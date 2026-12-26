use super::{Result, session_list, types::Command};
use rusqlite::{Connection as Database, params};
use std::{
    collections::HashMap,
    sync::{RwLock, RwLockReadGuard, RwLockWriteGuard},
};

pub const ORIGIN: &str = "connect";

pub const INDEXES: &str =
    "CREATE INDEX IF NOT EXISTS workspace_connects ON workspace_requests(sequence)
     WHERE json_extract(receipt,'$.origin')='connect';
     CREATE INDEX IF NOT EXISTS workspace_reroutes
     ON workspace_requests(json_extract(request,'$.command.thread'),sequence)
     WHERE json_extract(request,'$.command.operation') IN ('assign','return_thread');";

pub const CONNECTIONS: &str = "SELECT json_extract(c.request,'$.command.session') AS session,
           json_extract(c.request,'$.command.thread') AS thread,
           json_extract(c.receipt,'$.recorded_at') AS since,
           (SELECT json_extract(e.receipt,'$.recorded_at') FROM workspace_requests e
            WHERE json_extract(e.request,'$.command.operation') IN ('assign','return_thread')
            AND json_extract(e.request,'$.command.thread')=json_extract(c.request,'$.command.thread')
            AND e.sequence>c.sequence ORDER BY e.sequence LIMIT 1) AS until
    FROM workspace_requests c WHERE json_extract(c.receipt,'$.origin')='connect'";

pub fn fill_live(db: &Database) -> Result<()> {
    Ok(db.execute_batch(&format!(
        "CREATE TEMP TABLE IF NOT EXISTS live_connections(session TEXT,thread TEXT,since TEXT);
         DELETE FROM live_connections;
         INSERT INTO live_connections SELECT session,thread,since FROM ({CONNECTIONS}) WHERE until IS NULL"
    ))?)
}

pub fn live(db: &Database) -> Result<HashMap<String, String>> {
    let live = format!("SELECT thread,session FROM ({CONNECTIONS}) WHERE until IS NULL");
    let mut live = db.prepare(&live)?;
    let live = live.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(live.collect::<rusqlite::Result<_>>()?)
}

pub fn other_duty(
    db: &Database,
    provider: &str,
    connected: Option<&str>,
) -> Result<Option<String>> {
    Ok(db.query_row(
        "WITH same(id) AS (
             SELECT id FROM workspace_sessions WHERE json_extract(document,'$.provider_session')=?1)
         SELECT CASE
             WHEN EXISTS(SELECT 1 FROM workspace_commissions c, json_each(c.document,'$.sessions') s
                 WHERE c.revoked_at IS NULL AND s.value IN same) THEN 'This is main''s own session.'
             WHEN EXISTS(SELECT 1 FROM workspace_grants WHERE session IN same AND revoked_at IS NULL)
                 THEN 'This session is working under a grant from main.'
             WHEN EXISTS(SELECT 1 FROM workspace_threads WHERE session IN same AND id IS NOT ?2)
                 THEN 'This session already receives a conversation.' END",
        params![provider, connected],
        |row| row.get(0),
    )?)
}

pub fn only_duty(db: &Database) -> Result<()> {
    for (thread, session) in live(db)? {
        let provider = session_list::load_session(db, &session)?.provider_session;
        if let Some(duty) = other_duty(db, &provider, Some(&thread))? {
            let why = "A connected terminal has no other role; disconnect it first.";
            return Err(format!("{why} ({duty})").into());
        }
    }
    Ok(())
}

static MOVING: RwLock<()> = RwLock::new(());

pub type Typing = Option<RwLockReadGuard<'static, ()>>;

pub fn typing() -> Typing {
    MOVING.clear_poison();
    MOVING.try_read().ok()
}

pub fn moving(db: &Database, command: &Command) -> Result<Option<RwLockWriteGuard<'static, ()>>> {
    let (Command::Assign { thread, .. } | Command::ReturnThread { thread, .. }) = command else {
        return Ok(None);
    };
    let connected = live(db)?.contains_key(thread);
    Ok(connected.then(|| MOVING.write().unwrap_or_else(|error| error.into_inner())))
}
