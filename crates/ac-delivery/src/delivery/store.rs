use super::{
    generated::{self, Receiver, Refusal},
    hook, overlord, render,
    types::*,
    unread::Unread,
};
use crate::{
    journal, storage,
    threads::{
        self, connection, generated as ws_generated, images, main_history, session_list,
        types::{ConversationBasis, Thread},
    },
};
use ac_agents::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::{fs, path::Path, time::Duration};
const ENGINE: &str = "COALESCE((SELECT json_extract(s.document,'$.engine') FROM workspace_sessions s WHERE s.id=c.actor),'')";
const HELD: &str =
    "(SELECT amendment FROM workspace_acknowledgements a WHERE a.comment=c.id AND a.session=?2)";
const LATEST: &str = "(SELECT json_array(m.sequence,m.body,m.digest,m.recorded_at) FROM workspace_amendments m WHERE m.comment=c.id ORDER BY m.sequence DESC LIMIT 1)";
mod backlog;
mod pending;
mod prior;
mod selection;
pub use backlog::Backlog;
pub(super) use pending::Waiting;
pub use pending::{View, Within, pending_for, stopped_refreshed};
pub use selection::check_report;
pub(super) use selection::pending;
use selection::{UNREAD, rules};
const WATCHED: &str = "FROM workspace_deliveries d WHERE seen_at IS NULL AND json_extract(document,'$.hook') IS NULL AND rowid=(SELECT MAX(rowid) FROM workspace_deliveries WHERE session=d.session)";
const NOW: &str = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')";
pub mod hosts;
use hosts::{HostRead, observe, read_hosts, verdict};
mod observation;
mod only;
pub use observation::{given, recorded, started};
pub use only::Only;
mod undo;
pub(super) fn unseen(db: &Connection, session: &str) -> Result<Vec<u64>> {
    db
        .prepare("SELECT CAST((julianday('now')-julianday(sent_at))*86400 AS INTEGER) FROM workspace_deliveries WHERE seen_at IS NULL AND session=?1 UNION ALL SELECT CAST((julianday('now')-julianday(sent_at))*86400 AS INTEGER) FROM workspace_nudges WHERE session=?1")?
        .query_map([session], |r| r.get::<_, Option<i64>>(0))?
        .map(|age| Ok(u64::try_from(age?.unwrap_or(0).max(0))?))
        .collect::<Result<_>>()
}

pub fn project(
    db: &Connection,
    session: Option<&str>,
    every: &[Thread],
    only: Option<Only<'_>>,
    detail: bool,
    notices: &Notices<ConversationBasis>,
) -> Result<Projection> {
    let threads = only
        .map(|only| serde_json::to_string(only.threads))
        .transpose()?;
    let wanted = match only {
        Some(_) => "thread IN (SELECT value FROM json_each(?2)) AND (?1 IS NULL OR session=?1)",
        None => "?2 IS NULL AND (?1 IS NULL OR session=?1)",
    };
    let attempts = db
        .prepare(&format!("SELECT document,sent_at,seen_at,problem FROM workspace_deliveries WHERE {wanted} ORDER BY rowid"))?
        .query_map(params![session, threads], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .map(|row| {
            let (document, sent_at, seen_at, problem) = row?;
            Ok(Attempt {
                delivery: serde_json::from_str(&document)?,
                sent_at,
                seen_at,
                problem,
            })
        })
        .collect::<Result<_>>()?;
    let mut receivers = receivers_of(db, session)?;
    let history = only.is_some_and(|only| only.history);
    let only = only
        .map(|only| only.reached(db, &receivers, every))
        .transpose()?
        .flatten();
    let only = only.as_ref().map(|threads| Within { threads, history });
    let view = View::Board { detail };
    let pending = pending_for(db, session, (every, notices), only, view)?;
    for seen in &mut receivers {
        let refusal = refusing_now(db, seen)?;
        seen.action = generated::receiver_action_for(seen.receiver, refusal);
        seen.blocked = generated::receiver_blocked(seen.receiver, refusal);
    }
    let prior_main = prior_main(db, session)?;
    Ok(Projection {
        attempts,
        receivers,
        pending,
        prior_main,
    })
}

fn receivers_of(db: &Connection, session: Option<&str>) -> Result<Vec<Observation>> {
    let mut receivers: Vec<Observation> = journal::store::query(
        db,
        "SELECT document FROM workspace_receivers WHERE ?1 IS NULL OR session=?1 ORDER BY session",
        [session],
    )?;
    for seen in &mut receivers {
        seen.label = generated::receiver_label(seen.receiver);
    }
    Ok(receivers)
}

fn prior_main(
    db: &Connection,
    session: Option<&str>,
) -> Result<std::collections::BTreeMap<String, PriorMain>> {
    Ok(db
        .prepare(
            "SELECT p.comment,p.session,p.evidence,p.attempt FROM prior_main p
         JOIN delivery_posts c ON c.id=p.comment WHERE c.actor='commander'
         AND (?1 IS NULL OR c.receiver=?1)",
        )?
        .query_map([session], |r| {
            Ok((
                r.get(0)?,
                PriorMain {
                    session: r.get(1)?,
                    evidence: r.get(2)?,
                    attempt: r.get(3)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn of_session(db: &Connection, whole: &Projection, session: &str) -> Result<Projection> {
    fn own<T: Clone>(rows: &[T], is: impl Fn(&T) -> bool) -> Vec<T> {
        rows.iter().filter(|row| is(row)).cloned().collect()
    }
    Ok(Projection {
        attempts: own(&whole.attempts, |row| row.delivery.session == session),
        receivers: own(&whole.receivers, |row| row.session == session),
        pending: own(&whole.pending, |row| row.session == session),
        prior_main: prior_main(db, Some(session))?,
    })
}

fn refusing_now(db: &Connection, seen: &Observation) -> Result<Refusal> {
    if seen.refused.is_empty() {
        return Ok(Refusal::Absent);
    }
    let mut found = db.prepare_cached(&format!(
        "SELECT 1 {} AND c.id=?3 AND c.latest_digest=?4",
        UNREAD.replacen("WHERE thread=?1", "WHERE +thread=?1", 1)
    ))?;
    for message in &seen.refused {
        let thread = "SELECT thread FROM workspace_comments WHERE id=?1";
        let thread = db.query_row(thread, [&message.id], |r| r.get::<_, String>(0));
        if let Some(thread) = thread.optional()?
            && found.exists(params![thread, seen.session, message.id, message.digest])?
        {
            return Ok(seen
                .refusal
                .filter(|cause| *cause != Refusal::Absent)
                .unwrap_or(Refusal::Other));
        }
    }
    Ok(Refusal::Absent)
}

pub(super) fn identity() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("Generate delivery identity: {e}"))?;
    Ok(format!(
        "delivery-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

pub(super) fn claim(
    db: &mut Connection,
    root: &Path,
    (id, provider, host): (&str, &str, Option<&str>),
    known: Receiver,
    channel: Channel<'_>,
    checks: &Checks,
) -> Result<Option<(String, String, connection::Typing)>> {
    let limit = match channel {
        Channel::Hook(n) => Some(n),
        Channel::Pane(_) => None,
    };
    let tx = journal::store::begin(db)?;
    let session = session_list::load_session(&tx, id)?;
    let connected = connection::live(&tx)?.values().any(|one| one == id);
    let typing = connected.then(connection::typing).flatten();
    if connected && (limit.is_some() || typing.is_none()) {
        return Ok(None);
    }
    let at: String = tx.query_row(NOW, [], |r| r.get(0))?;
    let mut due = vec![];
    for pending in pending(&tx, Some(&session.id), View::Count, &checks.notices)? {
        let waiting = Waiting::read(&tx, &pending.thread, &session.id)?;
        let owed = match limit {
            Some(_) => generated::hooked(!pending.commander.is_empty(), true),
            None => generated::sendable(known, waiting.due(&tx, &at)?),
        };
        if owed {
            due.push((
                waiting.hold > 0 && !waiting.direct,
                waiting.oldest,
                pending.thread,
            ));
        }
    }
    due.sort();
    let (first, flying) = (due.into_iter().next(), unseen(&tx, id)?);
    let flying = generated::occupied(&flying);
    let granted = generated::granted(&session.provider_session, provider, first.is_some(), flying);
    let (true, Some((_, _, thread))) = (granted, first) else {
        return Ok(None);
    };
    if (checks.retired)(&tx, root, id)? {
        if let Channel::Pane(detail) = channel {
            *detail = "Input held: this peer worker has retired".into();
        }
        return Ok(None);
    }
    let mut rows = tx
        .prepare(&format!("SELECT id,digest,actor,recorded_at,{ENGINE},source,body,sequence,{HELD},{LATEST} {UNREAD} ORDER BY sequence"))?
        .query_map(params![thread, session.id], Unread::read)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.retain(|row| {
        limit.is_none() || generated::hooked(row.actor == "commander", limit.is_some())
    });
    rows.truncate(usize::try_from(generated::most())?);
    let (generation, kind, earlier): (i64, String, i64) = tx.query_row(
        "SELECT generation,json_extract(target,'$.kind'),(SELECT COUNT(*) FROM workspace_comments WHERE thread=?1 AND sequence<?2) FROM workspace_threads WHERE id=?1",
        params![thread, rows[0].sequence],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let id = identity()?;
    let reserve = limit.map_or(0, generated::reserve);
    let mut heading = render::heading(&id, &kind, &thread, earlier);
    if limit.is_some() {
        let fact = "The commander posted this on the workspace page at";
        heading.insert_str(0, &format!("{fact} {}, delivery {id}\n", rows[0].at));
    }
    let commander = kind == "main" && rows.iter().any(|r| r.actor == "commander");
    let reply = render::reply(&thread, commander, connected);
    let mut blocks = vec![];
    for row in &rows {
        blocks.push(render::block(
            heading.len() + usize::try_from(reserve)? + reply.len(),
            &render::Entry {
                id: &row.id,
                actor: &row.actor,
                at: &row.at,
                automated: generated::automated(&row.engine),
                images: images::from_source(&row.source)?.len(),
                body: &row.body,
                corrected: row.corrected.as_deref(),
            },
        ));
    }
    let (count, mut text) = render::text(heading, &blocks, reserve + reply.len() as u64);
    text.push_str(&reply);
    if count == 0 {
        return Ok(None);
    }
    let delivery = Delivery {
        id: id.clone(),
        session: session.id.clone(),
        provider_session: session.provider_session.clone(),
        host: host.map(str::to_owned),
        thread: thread.clone(),
        generation: u64::try_from(generation)?,
        hook: limit.is_some(),
        log: Some(prior::position(&tx)?),
        messages: rows[..count]
            .iter()
            .map(|row| Message {
                id: row.id.clone(),
                digest: row.digest.clone(),
                corrects: row.corrects,
            })
            .collect(),
    };
    tx.execute("INSERT INTO workspace_deliveries(id,thread,session,generation,document,sent_at) VALUES (?1,?2,?3,?4,?5,?6)",params![id,thread,session.id,generation,serde_json::to_string(&delivery)?,at])?;
    for (message, row) in delivery.messages.iter().zip(&rows) {
        tx.execute(
            "INSERT INTO workspace_acknowledgements(session,comment,recorded_at,amendment) VALUES (?1,?2,?3,?4) ON CONFLICT DO UPDATE SET amendment=excluded.amendment",
            params![session.id, message.id, at, i64::try_from(row.version)?],
        )?;
    }
    tx.commit()?;
    fs::File::open(root)?.sync_all()?;
    Ok(Some((id, text, typing)))
}
/// The number of the text `session` is recorded as holding of a message, if any.
pub fn held(db: &Connection, session: &str, comment: &str) -> Result<Option<u64>> {
    let held: Option<i64> = db
        .query_row(
            "SELECT amendment FROM workspace_acknowledgements WHERE session=?1 AND comment=?2",
            params![session, comment],
            |r| r.get(0),
        )
        .optional()?;
    Ok(held.map(u64::try_from).transpose()?)
}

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
    if nudging
        && let Some(local) = hosts.first()
        && let Some(panes) = &local.panes
    {
        super::nudge::tick(&mut db, &local.base, panes, &checks.notices)?;
    }
    Ok(None)
}

fn serve(
    db: &mut Connection,
    root: &Path,
    hosts: &[HostRead],
    (session, channel): (&str, Option<bool>),
    checks: &Checks,
) -> Result<()> {
    let session = session_list::load_session(db, session)?;
    let flying = generated::occupied(&unseen(db, &session.id)?);
    let (known, found) = verdict(hosts, &session.provider_session, flying);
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
    )
}

#[cfg(test)]
pub use selection::receipt_fact_selected_ids;

#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
mod tests;
