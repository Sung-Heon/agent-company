use super::{
    Result,
    types::{Proposal, Publication},
};
use crate::journal;
use rusqlite::Connection;

pub fn load(db: &Connection, id: &str) -> Result<Proposal> {
    journal::store::load(
        db,
        "SELECT document FROM workspace_proposals WHERE id=?1",
        id,
    )
}

pub fn published(db: &Connection, id: &str) -> Result<Publication> {
    journal::store::load(
        db,
        "SELECT document FROM workspace_publications WHERE id=?1 AND state='published'",
        id,
    )
}

pub(super) fn resolved(db: &Connection, thread: &str) -> Result<bool> {
    Ok(db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM workspace_message_outcomes o JOIN workspace_comments c ON c.id=o.source
         WHERE o.thread=?1 AND o.kind='resolved' AND c.actor='commander')",
    )?
    .query_row([thread], |row| row.get::<_, bool>(0))?)
}
