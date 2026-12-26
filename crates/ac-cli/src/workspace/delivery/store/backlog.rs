use super::{Checks, Delivery, Notices, Result, WATCHED, hook};
use crate::journal;
use rusqlite::Connection;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
const FULL_CHECK: Duration = Duration::from_secs(60);
const STAMP: &str = "SELECT json_array(
    (SELECT sequence FROM workspace_requests WHERE json_extract(request,'$.command.operation') IS NOT 'observe'
        ORDER BY sequence DESC LIMIT 1),
    (SELECT MAX(sequence) FROM journal),
    (SELECT MAX(sequence) FROM workspace_comments),
    (SELECT MAX(sequence) FROM workspace_amendments),
    (SELECT json_array(COUNT(*),COUNT(seen_at)) FROM workspace_deliveries),
    (SELECT id FROM workspace_deliveries ORDER BY rowid DESC LIMIT 1),
    (SELECT json_array(COUNT(*),MAX(id),COUNT(ended_at),MAX(ended_at)) FROM workspace_occurrences),
    (SELECT json_array(COUNT(*),COUNT(resolved_at)) FROM workspace_publications),
    (SELECT MAX(rowid) FROM workspace_threads))";

fn stamp(db: &Connection, notices: &Notices) -> Result<Vec<String>> {
    let mut seen = (notices.sources)(db)?;
    seen.push(db.query_row(STAMP, [], |r| r.get(0))?);
    Ok(seen)
}

#[derive(Clone)]
pub(super) struct Selected {
    pub(super) main: Option<String>,
    pub(super) waiting: BTreeMap<String, bool>,
    pub(super) marked: bool,
    pub(super) open: Vec<Delivery>,
    pub(super) nudging: bool,
    pub(super) recheck: Duration,
}

pub(in crate::workspace) struct Backlog {
    pub(super) checks: Checks,
    last: Mutex<Option<(Vec<String>, Instant, Selected)>>,
}

impl Backlog {
    pub(in crate::workspace) fn new(checks: Checks) -> Self {
        let last = Mutex::default();
        Self { checks, last }
    }

    pub(super) fn read(&self, db: &Connection, root: &Path, endpoint: &str) -> Result<Selected> {
        let mut last = self
            .last
            .lock()
            .map_err(|_| "Delivery selection lock failed")?;
        let now = stamp(db, &self.checks.notices)?;
        if let Some((seen, at, selected)) = &*last
            && *seen == now
            && at.elapsed() < FULL_CHECK
        {
            let recheck = FULL_CHECK.saturating_sub(at.elapsed());
            return Ok(Selected {
                recheck,
                ..selected.clone()
            });
        }
        let main = crate::workspace::lifecycle::main_session(db)?;
        let nudging = main.is_some()
            && crate::workspace::owed::all(db)?
                .iter()
                .any(|owed| Some(&owed.session) == main.as_ref());
        let (waiting, marked) = hook::mark(
            db,
            root,
            endpoint,
            super::super::Mark::Dispatch,
            &self.checks.notices,
        )?;
        let unwritten = !marked && waiting.values().any(|needs_hook| *needs_hook);
        let selected = Selected {
            main,
            waiting,
            marked,
            open: journal::store::query(db, &format!("SELECT document {WATCHED}"), [])?,
            nudging,
            recheck: FULL_CHECK,
        };
        *last = (!unwritten).then(|| (now, Instant::now(), selected.clone()));
        Ok(selected)
    }
}

#[cfg(test)]
#[path = "backlog_tests.rs"]
mod tests;
