use super::{Condition, Connection, Path, Result};
use crate::workspace::{readings, server::response_perf, types::Level};

pub(super) fn standing(db: &Connection, root: &Path) -> Result<Vec<Condition>> {
    let mut conditions = reported(db, |_| true)?;
    conditions.extend(pending(root));
    conditions.extend(response_perf::condition(root));
    Ok(conditions)
}

pub(super) fn reported(
    db: &Connection,
    keep: impl Fn(&Condition) -> bool,
) -> Result<Vec<Condition>> {
    let mut conditions = super::super::duty::all(db)?;
    conditions.retain(keep);
    for rows in conditions.chunk_by_mut(|a, b| a.session == b.session) {
        let sequence = readings::report_sequence(db, &rows[0].session)?;
        for row in rows {
            row.report_sequence = sequence;
        }
    }
    Ok(conditions)
}

fn pending(store: &Path) -> Option<Condition> {
    let marker = match std::fs::read_to_string(store.join("runtime/upgrade-pending")) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => String::new(),
    };
    let (since, revision) = marker
        .trim()
        .split_once(' ')
        .filter(|(_, revision)| crate::journal::oid(revision))
        .unwrap_or(("", "unknown revision"));
    Some(Condition {
        session: "installer".into(),
        subject: "Workspace upgrade".into(),
        level: Level::Attention,
        reported: Level::Attention,
        stale: false,
        summary: format!(
            "Installation incomplete. Check ./install.sh before continuing. Revision {revision:.12}."
        ),
        since: since.into(),
        observed_at: since.into(),
        report_sequence: None,
        valid_seconds: 0,
        occurrence: None,
    })
}
