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
    threads::{connection, session_list},
};
use ac_agents::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_DELIVERIES: usize = 8;

struct Claimed {
    id: String,
    text: String,
    _typing: connection::Typing,
}

struct Prepared<'a> {
    session: String,
    provider_session: String,
    known: Receiver,
    detail: String,
    ended_gone: bool,
    channel: Option<bool>,
    surveyed: Option<&'a [Message]>,
    target: Option<(&'a HostRead, &'a overlord::Pane)>,
    claimed: Option<Claimed>,
}

pub fn tick(
    root: &Path,
    base: Option<&str>,
    endpoint: &str,
    primary: bool,
    backlog: &Backlog,
) -> Result<Option<Duration>> {
    let (path, checks) = (root.join("journal.sqlite3"), &backlog.checks);
    let (mut waiting, marked, nudging, mut open, targets);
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
        targets = selected.targets;
        nudging = primary && selected.nudging;
        waiting.retain(|id, _| belongs(id));
        backlog.forget_outside(belongs, &waiting)?;
        if waiting.is_empty() && open.is_empty() && !nudging {
            return Ok(Some(selected.recheck));
        }
    }
    let started = Instant::now();
    let hosts = read_hosts(base);
    let finished = Instant::now();
    let mut roster: Vec<_> = hosts
        .iter()
        .map(|host| (host.name.clone(), host.base.clone()))
        .collect();
    roster.sort_unstable();
    let mut db = storage::database(&path)?;
    observe(&db, &hosts, open)?;
    let mut prepared = Vec::new();
    for (session, needs_hook) in &waiting {
        match prepare(
            &mut db,
            root,
            &hosts,
            (
                session,
                needs_hook.then_some(marked),
                targets.get(session).map(Vec::as_slice),
            ),
            checks,
            |missed| backlog.confirm_absent(session, (started, finished), &roster, missed),
        ) {
            Ok(Some(item)) => prepared.push(item),
            Ok(None) => {}
            Err(error) => {
                let _ = backlog.confirm_absent(session, (started, finished), &roster, None);
                eprintln!("Agent Company could not deliver input to {session}: {error}");
            }
        }
    }
    let outcomes = deliver_all(&prepared);
    for (item, outcome) in prepared.into_iter().zip(outcomes) {
        let session = item.session.clone();
        if let Err(error) = finish(&mut db, &hosts, item, outcome, checks) {
            let _ = backlog.confirm_absent(&session, (started, finished), &roster, None);
            eprintln!("Agent Company could not deliver input to {session}: {error}");
        }
    }
    if nudging {
        nudge::tick(&mut db, &hosts, &checks.notices)?;
    }
    Ok(None)
}

fn known_agent(agent: &str) -> bool {
    ac_agents::worker::worker(agent).is_some()
}

fn could_run(engine: &str, agent: &str, observed: Option<&str>, legacy: bool) -> bool {
    if agent == "shell" {
        return false;
    }
    let expected = match observed {
        Some(observed) => observed,
        None if legacy && !generated::automated(engine) => engine,
        None => return !legacy,
    };
    !known_agent(expected) || !known_agent(agent) || expected == agent
}

fn observed_agent(db: &Connection, session: &str) -> Result<(Option<String>, bool)> {
    let agent = db
        .query_row(
            "SELECT json_extract(document,'$.agent') FROM workspace_deliveries WHERE session=?1 AND json_extract(document,'$.agent') IS NOT NULL ORDER BY rowid DESC LIMIT 1",
            [session],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let legacy = agent.is_none()
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspace_deliveries WHERE session=?1 AND json_extract(document,'$.agent') IS NULL AND json_extract(document,'$.hook') IS NOT 1)",
            [session],
            |r| r.get(0),
        )?;
    Ok((agent, legacy))
}

fn prepare<'a>(
    db: &mut Connection,
    root: &Path,
    hosts: &'a [HostRead],
    (session, channel, surveyed): (&str, Option<bool>, Option<&'a [Message]>),
    checks: &Checks,
    confirm: impl FnOnce(Option<&[Message]>) -> Result<bool>,
) -> Result<Option<Prepared<'a>>> {
    let session = session_list::load_session(db, session)?;
    let flying = generated::occupied(&unseen(db, &session.id)?);
    let (known, found) = verdict(hosts, &session.provider_session, flying);
    let absent = known == Receiver::Unmatched && super::ended(db, &session.id)?;
    let uncertain = if absent {
        let (observed, legacy) = observed_agent(db, &session.id)?;
        hosts
            .iter()
            .flat_map(|h| h.panes.iter().flatten())
            .any(|p| {
                could_run(&session.engine, &p.agent, observed.as_deref(), legacy)
                    && (p.state_approx
                        || p.session_id
                            .as_deref()
                            .is_none_or(|id| id.trim().is_empty()))
            })
    } else {
        false
    };
    let known = if uncertain {
        Receiver::Approximate
    } else {
        known
    };
    let ended_gone = absent && !uncertain;
    let confirmed = confirm(if ended_gone { surveyed } else { None })?;
    if ended_gone && !confirmed {
        return Ok(None);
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
        _ if ended_gone => "The session ended; its selected messages were not delivered".into(),
        _ => String::new(),
    };
    let target = found.filter(|_| generated::sendable(known, true));
    let claimed = if let Some((host, pane)) = target {
        claim(
            db,
            root,
            (
                &session.id,
                &session.provider_session,
                (!host.name.is_empty()).then_some(host.name.as_str()),
            ),
            Some(pane.agent.as_str()),
            known,
            Channel::Pane(&mut detail),
            checks,
        )?
        .map(|(id, text, _typing)| Claimed { id, text, _typing })
    } else {
        None
    };
    Ok(Some(Prepared {
        session: session.id,
        provider_session: session.provider_session,
        known,
        detail,
        ended_gone,
        channel,
        surveyed,
        target,
        claimed,
    }))
}

type DeliveryOutcome = std::result::Result<Option<overlord::Refused>, String>;

fn send_one(item: &Prepared<'_>) -> DeliveryOutcome {
    let (Some((host, pane)), Some(claimed)) = (item.target, &item.claimed) else {
        return Ok(None);
    };
    overlord::deliver(
        &host.base,
        pane,
        &item.provider_session,
        &claimed.id,
        &claimed.text,
    )
    .map_err(|error| error.to_string())
}

fn deliver_all(prepared: &[Prepared<'_>]) -> Vec<Option<DeliveryOutcome>> {
    let mut by_pane: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (index, item) in prepared.iter().enumerate() {
        if let (Some((host, pane)), Some(_)) = (item.target, &item.claimed) {
            by_pane
                .entry((host.base.as_str(), pane.pane.as_str()))
                .or_default()
                .push(index);
        }
    }
    let lanes: Vec<Vec<usize>> = by_pane.into_values().collect();
    let workers = lanes.len().min(MAX_DELIVERIES);
    let mut outcomes: Vec<Option<DeliveryOutcome>> = (0..prepared.len()).map(|_| None).collect();
    if workers <= 1 {
        for lane in lanes {
            for index in lane {
                outcomes[index] = Some(send_one(&prepared[index]));
            }
        }
        return outcomes;
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<DeliveryOutcome>>> =
        (0..prepared.len()).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let lane_index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(lane) = lanes.get(lane_index) else {
                        break;
                    };
                    for &index in lane {
                        let result = send_one(&prepared[index]);
                        if let Ok(mut slot) = slots[index].lock() {
                            *slot = Some(result);
                        }
                    }
                }
            });
        }
    });
    for (index, slot) in slots.into_iter().enumerate() {
        let result = slot.into_inner().ok().flatten();
        outcomes[index] = match (result, &prepared[index].claimed) {
            (Some(outcome), _) => Some(outcome),
            (None, Some(_)) => Some(Err("delivery worker panicked".into())),
            (None, None) => None,
        };
    }
    outcomes
}

fn finish(
    db: &mut Connection,
    hosts: &[HostRead],
    mut item: Prepared<'_>,
    outcome: Option<DeliveryOutcome>,
    checks: &Checks,
) -> Result<()> {
    let failed = |db: &Connection, id: &str, problem: String| {
        db.execute(
            "UPDATE workspace_deliveries SET problem=?2 WHERE id=?1",
            params![id, problem],
        )
    };
    let (mut refused, mut refusal) = (vec![], None);
    if let (Some((host, _)), Some(claimed), Some(outcome)) =
        (item.target, item.claimed.take(), outcome)
    {
        match outcome {
            Ok(None) => {}
            Ok(Some((cause, reason))) => match undo::undo(db, &item.session, &claimed.id) {
                Ok(delivery) => {
                    refused = delivery.messages;
                    refusal = Some(cause);
                    item.detail = if host.name == hosts[0].name {
                        reason
                    } else {
                        format!("{}: {reason}", host.name)
                    };
                }
                Err(error) => {
                    eprintln!(
                        "ac: refused delivery {} was not taken back: {error:#}",
                        claimed.id
                    );
                    if let Err(record) = failed(db, &claimed.id, undo::undo_failed_problem(&error))
                    {
                        eprintln!(
                            "ac: the failed take-back of {} was not recorded: {record:#}",
                            claimed.id
                        );
                    }
                }
            },
            Err(error) => {
                failed(db, &claimed.id, error)?;
            }
        }
    }
    let proven = db.query_row("SELECT EXISTS(SELECT 1 FROM workspace_deliveries WHERE session=?1 AND json_extract(document,'$.hook'))", [&item.session], |r| r.get(0))?;
    let off = generated::channel_note(item.channel.is_some(), item.channel == Some(true), proven);
    let said = [item.detail, off]
        .into_iter()
        .filter(|part| !part.is_empty());
    let record = |db: &Connection, missed| {
        observation::note(
            db,
            &item.session,
            item.known,
            said.collect::<Vec<_>>().join(" · "),
            (refused, refusal),
            item.target
                .as_ref()
                .map(|(h, p)| (h.base.as_str(), p.pane.as_str())),
            missed,
        )
    };
    if !item.ended_gone {
        return record(db, vec![]);
    }
    let tx = crate::journal::store::begin(db)?;
    if super::ended(&tx, &item.session)? {
        let (_, mut current) = super::targets(&tx, Some(&item.session), &checks.notices)?;
        if let Some(current) = current.remove(&item.session)
            && item.surveyed == Some(current.as_slice())
        {
            record(&tx, current)?;
            tx.commit()?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn serve(
    db: &mut Connection,
    root: &Path,
    hosts: &[HostRead],
    (session, channel, surveyed): (&str, Option<bool>, Option<&[Message]>),
    checks: &Checks,
    confirm: impl FnOnce(Option<&[Message]>) -> Result<bool>,
) -> Result<()> {
    let Some(item) = prepare(
        db,
        root,
        hosts,
        (session, channel, surveyed),
        checks,
        confirm,
    )?
    else {
        return Ok(());
    };
    let outcome = item.claimed.is_some().then(|| send_one(&item));
    finish(db, hosts, item, outcome, checks)
}
