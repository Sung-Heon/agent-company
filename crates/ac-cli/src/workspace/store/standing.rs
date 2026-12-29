use super::{Condition, Connection, Path, Result};
use crate::workspace::{readings, server::response_perf, types::Level};

pub(super) fn standing(db: &Connection, root: &Path) -> Result<Vec<Condition>> {
    let mut conditions = reported(db, |_| true)?;
    conditions.extend(pending(root));
    conditions.extend(response_perf::condition(root));
    conditions.extend(terminal_conditions(root));
    Ok(conditions)
}

fn timestamp(ms: u64) -> String {
    time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64)
        .ok()
        .and_then(|at| {
            at.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".into())
}

fn terminal_conditions(root: &Path) -> Vec<Condition> {
    let now = crate::workspace::worker::this_machine::now_ms();
    crate::workspace::worker::machines::terminal_readings(root, now)
        .into_iter()
        .filter_map(|row| {
            let (level, summary, stale) = match (
                row.fresh,
                row.installed.as_deref(),
                row.running.as_deref(),
            ) {
                (true, Some(installed), Some(running)) if installed == running => return None,
                (true, Some(installed), Some(running)) => (
                    Level::Attention,
                    format!(
                        "Running terminal server differs from the installed build on {} (running {}, installed {}).",
                        row.host,
                        &running[..12],
                        &installed[..12]
                    ),
                    false,
                ),
                (true, _, _) => (
                    Level::Unknown,
                    format!(
                        "Terminal server source is unknown on {} (old or unreachable server, or refresh failure).",
                        row.host
                    ),
                    false,
                ),
                (false, _, _) => (
                    Level::Unknown,
                    format!(
                        "Terminal server source is unknown on {} ({} sample).",
                        row.host,
                        if row.checked_at == 0 { "missing" } else { "expired" }
                    ),
                    row.checked_at != 0,
                ),
            };
            let when = timestamp(row.checked_at);
            Some(Condition {
                session: "controller".into(),
                subject: format!("Terminal server on {}", row.host),
                level,
                reported: level,
                stale,
                summary,
                since: when.clone(),
                observed_at: when,
                report_sequence: None,
                valid_seconds: 1200,
                occurrence: None,
            })
        })
        .collect()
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
