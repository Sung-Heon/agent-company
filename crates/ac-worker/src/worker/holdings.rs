pub use super::ledger::prefix;
use super::{Result, cron_recovery, ledger, slot_files};
use crate::board::StartHold;
use crate::journal::{Journal, generated::Phase, prerequisites};
use crate::slots;
use ac_agents::file_lock::FileLock;
use serde::Serialize;
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path};

pub type HeldSince = (String, Option<String>, Option<i64>);

#[derive(Serialize)]
enum Place {
    Slot(u64),
    Peer(String),
}

#[derive(Serialize)]
pub(super) struct Hold {
    pub owner: String,
    pub task: Option<String>,
    turn: Option<(String, cron_recovery::Cover)>,
    since: Option<i64>,
    place: Place,
    live: bool,
}

fn pane_live(files: &Path, record: &Value, panes: &[super::overlord::Pane]) -> bool {
    let recorded = record["pid"]
        .as_i64()
        .and_then(|pid| i32::try_from(pid).ok());
    let child = fs::read_to_string(files.join("agent")).ok();
    if panes
        .iter()
        .any(|p| super::pane::recorded(record, child.as_deref(), p))
    {
        return true;
    }
    let agent = child.and_then(|text| text.trim().parse().ok());
    let mut pids = recorded
        .into_iter()
        .chain(agent)
        .filter(|p| *p > 0)
        .filter_map(rustix::process::Pid::from_raw)
        .peekable();
    pids.peek().is_none()
        || pids.any(|pid| rustix::process::test_kill_process(pid) != Err(rustix::io::Errno::SRCH))
}

fn in_slots(list: &Value, panes: &[super::overlord::Pane]) -> Result<Vec<Hold>> {
    let mut found = Vec::new();
    for slot in list["slots"].as_array().into_iter().flatten() {
        let (Some(owner), Some(tree)) = (slot["owner"].as_str(), slot["tree"].as_str()) else {
            continue;
        };
        let mut live = true;
        let (task, turn, since) = if owner.starts_with("cron2-") {
            match cron_recovery::holding(slot) {
                Some((task, cover)) if cover.sortie.is_some() => (None, Some((task, cover)), None),
                Some((task, _)) => (Some(task), None, None),
                None => (None, None, None),
            }
        } else {
            let files = slot_files::control(Path::new(tree))?;
            let record: Value = fs::read(files.join("worker.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            live = pane_live(&files, &record, panes);
            (
                record["task"].as_str().map(str::to_owned),
                None,
                record["started"].as_i64(),
            )
        };
        found.push(Hold {
            owner: owner.to_owned(),
            task,
            turn,
            since,
            live,
            place: Place::Slot(slot["slot"].as_u64().unwrap_or_default()),
        });
    }
    Ok(found)
}

fn with_peers(store: &Path, list: &Value) -> Result<Vec<Hold>> {
    let peers = ledger::open(store)?;
    let mut held = in_slots(list, &[])?;
    held.retain(|slot| {
        let same = |peer: &ledger::Reservation| {
            peer.name == slot.owner && slot.task.as_ref().is_none_or(|task| *task == peer.task)
        };
        !peers.iter().any(same)
    });
    held.extend(peers.into_iter().map(|peer| Hold {
        owner: peer.name,
        task: Some(peer.task),
        turn: None,
        since: Some(peer.reserved_at),
        live: true,
        place: Place::Peer(peer.host),
    }));
    Ok(held)
}

pub(super) fn held(panes: &[super::overlord::Pane]) -> Result<Vec<Hold>> {
    in_slots(&slots::list()?, panes)
}

/// Local slots and open peer reservations: every starter on the controller must see both.
pub(super) fn held_all(store: &Path) -> Result<Vec<Hold>> {
    with_peers(store, &slots::list()?)
}

pub fn held_saved(store: &Path) -> Result<Vec<HeldSince>> {
    let held = with_peers(store, &slots::peek()?)?;
    Ok(held
        .into_iter()
        .filter(|h| h.live)
        .map(|h| (h.owner, h.task.or(h.turn.map(|(task, _)| task)), h.since))
        .collect())
}

/// Include a partially recorded automatic start when looking for a collision.
pub(super) fn already_held(held: &[Hold], task: &str, current: Option<&str>) -> bool {
    holder(held, task, current).is_some()
}

/// The first holder `already_held` finds: a session named for the task, or one whose record
/// names it.
fn holder<'a>(held: &'a [Hold], task: &str, current: Option<&str>) -> Option<&'a Hold> {
    let prefix = prefix(task);
    held.iter().filter(|h| h.live).find(|hold| {
        hold.owner.starts_with(&prefix)
            || hold.task.as_deref() == Some(task)
            || matches!((&hold.turn, current), (Some((_, c)),Some(s)) if c.names(s))
    })
}

pub fn serialize_launches(store: &Path) -> Result<FileLock> {
    let file = fs::File::create(store.join("worker-launch.lock"))?;
    Ok(FileLock::wait(file)?)
}

pub(super) fn launch_lock(store: &Path, task: &str) -> Result<FileLock> {
    let lock = serialize_launches(store)?;
    let name = prefix(task);
    let held = held_all(store)?;
    if held.iter().any(|h| h.live && h.owner.starts_with(&name)) {
        return Err(format!("A worker already holds a slot for task {task}").into());
    }
    Ok(lock)
}

/// What a board's validator reads of the slots: the record, whose generations only grow, and each
/// held slot's worker record, which names its task and start time.
pub(super) fn tag(root: &Path) -> impl Serialize + use<> {
    let held = slots::peek()
        .ok()
        .and_then(|list| in_slots(&list, &[]).ok());
    (slots::stamp(), held, ledger::tag(root))
}

pub fn beside_store(store: &Path) -> String {
    let mut marks = super::sweep::retained_names(store);
    marks.sort();
    crate::storage::digest(&serde_json::to_vec(&(tag(store), marks)).unwrap_or_default())
}

/// Why each ready task is not offered, read once for a board from the slot record as last
/// saved, so it never waits for a claim preparing its tree: the hold a new start would find, or,
/// when the ledgers cannot be read, that each is unread.
pub fn starts(store: &Path, journal: &Journal) -> HashMap<String, StartHold> {
    let ready = journal.tasks.iter().filter(|task| {
        task.state.phase == Phase::Ready
            || prerequisites::released(task, prerequisites::among(&journal.tasks))
    });
    let read = slots::peek().and_then(|list| with_peers(store, &list));
    match read {
        Ok(held) => ready
            .filter_map(|task| {
                let start = hold(&held, &task.id, task.current_sortie.as_deref())?;
                Some((task.id.clone(), start))
            })
            .collect(),
        Err(error) => ready
            .map(|task| (task.id.clone(), StartHold::unread(&error.to_string())))
            .collect(),
    }
}

pub(super) fn hold(held: &[Hold], task: &str, current: Option<&str>) -> Option<StartHold> {
    let Hold {
        owner,
        since,
        place,
        ..
    } = holder(held, task, current)?;
    let from = since.map_or(String::new(), |at| format!(" since {} UTC", until_text(at)));
    let (kind, who, next) = match place {
        Place::Peer(host) => (
            "peer",
            format!("{owner} on {host}{from}"),
            format!("{owner} on {host} takes it, or its reservation finishes"),
        ),
        Place::Slot(number) => (
            "slot",
            format!("{owner} in slot {number}{from}"),
            format!("{owner} takes it, or main releases slot {number}"),
        ),
    };
    Some(StartHold {
        since: since.and_then(crate::task_time::stamp),
        kind,
        by: owner.clone(),
        grounds: format!("{kind}_held {task}: {who}"),
        who,
        next,
    })
}

fn until_text(deadline: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(deadline)
        .map(|t| {
            let (h, m, s) = t.to_hms();
            format!("{} {h:02}:{m:02}:{s:02}", t.date())
        })
        .unwrap_or_else(|_| deadline.to_string())
}

#[test]
fn a_worker_with_a_slot_and_an_open_peer_start_is_one_hold() {
    let dir = tempfile::tempdir().unwrap();
    let start = "INSERT INTO peer_starts VALUES('w1','t1','peer','{}',0,5,NULL,'registered')";
    let db = ledger::write(dir.path()).unwrap();
    db.execute(start, []).unwrap();
    let slot = |number: u64, owner: &str| serde_json::json!({"slot":number,"owner":owner,"tree":dir.path().join(owner).join("tree")});
    let list = serde_json::json!({"slots":[slot(1, "w1"), slot(2, "w2")]});
    let held = with_peers(dir.path(), &list).unwrap();
    let held: Vec<_> = held.into_iter().map(|h| (h.owner, h.task)).collect();
    let one = |owner: &str, task: Option<&str>| (owner.to_owned(), task.map(str::to_owned));
    assert_eq!(held, [one("w2", None), one("w1", Some("t1"))]);
}
