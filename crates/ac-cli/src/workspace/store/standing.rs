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
    if ms == 0 {
        return String::new();
    }
    time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64)
        .ok()
        .and_then(|at| {
            at.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

fn terminal_conditions(root: &Path) -> Vec<Condition> {
    let now = crate::workspace::worker::this_machine::now_ms();
    crate::workspace::worker::machines::terminal_readings(root, now)
        .into_iter()
        .filter_map(|row| {
            let when = timestamp(row.checked_at);
            let sources = row.installed.as_deref().zip(row.running.as_deref());
            let reported = match sources {
                None => Level::Unknown,
                Some(_) if when.is_empty() => Level::Unknown,
                Some((a, b)) if a == b => Level::Ok,
                Some(_) => Level::Attention,
            };
            let stale = !row.fresh && !when.is_empty();
            let level = if stale { Level::Unknown } else { reported };
            let summary = match (level, sources) {
                (Level::Ok, _) => return None,
                (Level::Attention, Some((installed, running))) => format!(
                    "Running terminal server differs from the installed build on {} (running {}, installed {}).",
                    row.host, &running[..12], &installed[..12]
                ),
                _ => {
                    let why = if when.is_empty() {
                        "missing sample"
                    } else if stale {
                        "expired sample"
                    } else {
                        "old or unreachable server, or refresh failure"
                    };
                    format!("Terminal server source is unknown on {} ({why}).", row.host)
                }
            };
            Some(Condition {
                session: "controller".into(),
                subject: format!("Terminal server on {}", row.host),
                level,
                reported,
                stale,
                summary,
                since: String::new(),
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

#[cfg(test)]
mod terminal_tests {
    use super::*;
    use serde_json::json;

    #[rustfmt::skip]
    #[test]
    fn terminal_conditions_name_differing_unknown_machines_and_hide_matches() {
        let dir = tempfile::tempdir().unwrap();
        let at = crate::workspace::worker::this_machine::now_ms();
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let write = |name: &str, body: String| std::fs::write(dir.path().join(name), body).unwrap();
        write("worker-peers-overlord.json", json!({"v":{"installed":a,"running":b,"checked_at":at},"u":{"installed":a,"running":null,"checked_at":at}}).to_string());
        assert_eq!(terminal_conditions(dir.path()).iter().map(|r| (r.subject.as_str(), r.level)).collect::<Vec<_>>(), [("Terminal server on u", Level::Unknown), ("Terminal server on v", Level::Attention)]);
        write("worker-peers-overlord.json", json!({"v":{"installed":a,"running":a,"checked_at":at},"u":{"installed":a,"running":a,"checked_at":at}}).to_string());
        assert!(terminal_conditions(dir.path()).is_empty());
        write("worker-peers-overlord.json", json!({"v":{"installed":a,"running":a,"checked_at":0}}).to_string());
        let missing = terminal_conditions(dir.path());
        assert_eq!((missing.len(), missing[0].level, missing[0].stale), (1, Level::Unknown, false));
        assert!(missing[0].since.is_empty() && missing[0].observed_at.is_empty());
        write("worker-peers-overlord.json", json!({"v":{"installed":a,"running":b,"checked_at":at-1_300_000}}).to_string());
        let expired = terminal_conditions(dir.path());
        assert_eq!((expired[0].level, expired[0].reported, expired[0].stale), (Level::Unknown, Level::Attention, true));
        write("worker-peers-overlord.json", "{}".into());
        write("worker-local-overlord.json", json!({"host":"local","installed":a,"running":b,"checked_at":at}).to_string());
        std::fs::create_dir_all(dir.path().join("runtime/current")).unwrap();
        let stamp = "runtime/current/overlord-source";
        write(stamp, a.clone());
        let local = terminal_conditions(dir.path());
        assert_eq!((local.len(), local[0].subject.as_str(), local[0].level), (1, "Terminal server on local", Level::Attention));
        write(stamp, b.clone());
        assert_eq!(terminal_conditions(dir.path())[0].level, Level::Unknown);
        write("worker-local.json", json!([{"host":"local","checked_at":at,"agents":{}},["v","u"]]).to_string());
        write("worker-peers-overlord.json", json!({"v":{"installed":a,"running":a,"checked_at":at},"removed":{},"u":false}).to_string());
        assert_eq!(terminal_conditions(dir.path()).iter().map(|r| r.subject.as_str()).collect::<Vec<_>>(), ["Terminal server on local", "Terminal server on u"]);
        write("worker-peers-overlord.json", "{}".into());
        write("worker-local-overlord.json", json!({"host":"moved","installed":b,"running":b,"checked_at":at}).to_string());
        assert_eq!(terminal_conditions(dir.path()).len(), 3);
    }
}
