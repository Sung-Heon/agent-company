use super::{
    Backlog, claim,
    hosts::{HostRead, observe, read_hosts, verdict},
    observation, undo, unseen,
};
use crate::{
    delivery::{
        generated::{self, Receiver},
        nudge, overlord,
        types::{Channel, Checks, Message},
    },
    storage,
    threads::session_list,
};
use ac_agents::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, time::Duration};

pub fn tick(
    root: &Path,
    base: Option<&str>,
    endpoint: &str,
    primary: bool,
    backlog: &Backlog,
) -> Result<Option<Duration>> {
    let (path, checks) = (root.join("journal.sqlite3"), &backlog.checks);
    let (mut waiting, marked, nudging, mut open);
    {
        let db = storage::read_database(&path)?;
        let selected = backlog.read(&db, root, endpoint)?;
        let main = selected.main;
        if primary && main.is_none() {
            return Ok(Some(selected.recheck));
        }
        let belongs = |id: &str| (main.as_deref() == Some(id)) == primary;
        open = selected.open;
        open.retain(|d| belongs(&d.session));
        (waiting, marked) = (selected.waiting, selected.marked);
        nudging = primary && selected.nudging;
        waiting.retain(|id, _| belongs(id));
        if waiting.is_empty() && open.is_empty() && !nudging {
            return Ok(Some(selected.recheck));
        }
    }
    let hosts = read_hosts(base);
    let mut db = storage::database(&path)?;
    observe(&db, &hosts, open)?;
    for (session, needs_hook) in waiting {
        if let Err(error) = serve(
            &mut db,
            root,
            &hosts,
            (&session, needs_hook.then_some(marked)),
            checks,
        ) {
            eprintln!("Agent Company could not deliver input to {session}: {error}");
        }
    }
    if nudging {
        nudge::tick(&mut db, &hosts, &checks.notices)?;
    }
    Ok(None)
}

pub(super) fn serve(
    db: &mut Connection,
    root: &Path,
    hosts: &[HostRead],
    (session, channel): (&str, Option<bool>),
    checks: &Checks,
) -> Result<()> {
    let session = session_list::load_session(db, session)?;
    let flying = generated::occupied(&unseen(db, &session.id)?);
    let (known, found) = verdict(hosts, &session.provider_session, flying);
    let ended_gone = found.is_none()
        && matches!(known, Receiver::Unmatched | Receiver::Unanswered)
        && super::ended(db, &session.id)?;
    let mut missed = vec![];
    if ended_gone {
        for pending in super::pending(
            db,
            Some(&session.id),
            super::View::Board { detail: true },
            &checks.notices,
        )? {
            for m in pending.messages {
                missed.push(Message {
                    id: m.id,
                    digest: m.digest,
                    corrects: None,
                });
            }
        }
        let wanted = match known {
            Receiver::Unmatched => "unmatched",
            _ => "unanswered",
        };
        let prior: Option<(String, String)> = db.query_row("SELECT COALESCE(json_extract(document,'$.receiver'),''), COALESCE(json_extract(document,'$.missed'),'[]') FROM workspace_receivers WHERE session=?1", [&session.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((receiver, list)) = prior
            && list == serde_json::to_string(&missed)?
            && (receiver == wanted || (known == Receiver::Unanswered && receiver == "unmatched"))
        {
            return Ok(());
        }
    }
    let mut detail = match known {
        Receiver::Unanswered => hosts
            .iter()
            .filter(|host| host.panes.is_none())
            .map(|host| {
                if host.name.is_empty() {
                    host.problem.clone()
                } else {
                    format!("{}: {}", host.name, host.problem)
                }
            })
            .collect::<Vec<_>>()
            .join("; "),
        Receiver::Busy => found
            .map(|(host, pane)| host.busy(&hosts[0], pane))
            .unwrap_or_default(),
        _ => String::new(),
    };
    if ended_gone {
        detail = "The session ended; its selected messages were not delivered".into();
    }
    let target = found.filter(|_| generated::sendable(known, true));
    let failed = |db: &Connection, id: &str, problem: String| {
        db.execute(
            "UPDATE workspace_deliveries SET problem=?2 WHERE id=?1",
            params![id, problem],
        )
    };
    let (mut refused, mut refusal) = (vec![], None);
    if let Some((host, pane)) = target
        && let Some((id, text, _typing)) = claim(
            db,
            root,
            (
                &session.id,
                &session.provider_session,
                (!host.name.is_empty()).then_some(host.name.as_str()),
            ),
            known,
            Channel::Pane(&mut detail),
            checks,
        )?
    {
        match overlord::deliver(&host.base, pane, &session.provider_session, &id, &text) {
            Ok(None) => {}
            Ok(Some((cause, reason))) => match undo::undo(db, &session.id, &id) {
                Ok(delivery) => {
                    refused = delivery.messages;
                    refusal = Some(cause);
                    detail = if host.name == hosts[0].name {
                        reason
                    } else {
                        format!("{}: {reason}", host.name)
                    };
                }
                Err(error) => {
                    eprintln!("ac: refused delivery {id} was not taken back: {error:#}");
                    if let Err(record) = failed(db, &id, undo::undo_failed_problem(&error)) {
                        eprintln!("ac: the failed take-back of {id} was not recorded: {record:#}");
                    }
                }
            },
            Err(error) => {
                failed(db, &id, error.to_string())?;
            }
        }
    }
    let proven = db.query_row("SELECT EXISTS(SELECT 1 FROM workspace_deliveries WHERE session=?1 AND json_extract(document,'$.hook'))", [&session.id], |r| r.get(0))?;
    let off = generated::channel_note(channel.is_some(), channel == Some(true), proven);
    let said = [detail, off].into_iter().filter(|part| !part.is_empty());
    observation::note(
        db,
        &session.id,
        known,
        said.collect::<Vec<_>>().join(" · "),
        (refused, refusal),
        target
            .as_ref()
            .map(|(h, p)| (h.base.as_str(), p.pane.as_str())),
        missed,
    )
}
