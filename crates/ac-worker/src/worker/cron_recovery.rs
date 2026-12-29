use super::cron_observe::{Host, Observe};
use super::cron_work::Stopped;
use super::{Result, slots, wake_files};
use ac_agents::file_lock::FileLock;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

pub(super) fn lock() -> Result<FileLock> {
    let root = slots::root()?;
    fs::create_dir_all(&root)?;
    Ok(FileLock::wait(fs::File::create(root.join("cron.lock"))?)?)
}

pub(super) fn holding(slot: &Value) -> Option<(String, Option<String>)> {
    let record = wake_files::record(slot)?;
    let task = record["handed"].as_str()?;
    let gone = turn(slot)
        .and_then(|turn| ended(&Host, turn.boot, turn.group))
        .is_ok_and(|(_, _, gone)| gone);
    (!gone).then(|| {
        (
            task.to_owned(),
            record["sortie"].as_str().map(str::to_owned),
        )
    })
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Cover {
    pub unknown: bool,
    pub(super) sortie: Option<String>,
    pub(super) before: BTreeSet<String>,
    pub(super) prefix: String,
    pub(super) actor: Option<String>,
}

impl Cover {
    fn read(record: &Value) -> Self {
        let owner = record["owner"].as_str().unwrap_or_default();
        Self {
            sortie: record["sortie"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            actor: record["actor"].as_str().map(str::to_owned),
            prefix: format!("ws-{}", wake_files::prefix(owner)),
            before: record["before"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
            unknown: false,
        }
    }

    fn names(&self, sortie: &str) -> bool {
        self.sortie.as_deref() == Some(sortie)
            || (!self.before.contains(sortie) && sortie.starts_with(&self.prefix))
    }

    fn covers(&self, stopped: &Stopped, actor: &Value) -> bool {
        super::generated::cron_covers(
            false,
            self.sortie.is_some(),
            self.names(&stopped.sortie),
            stopped
                .sortie
                .strip_prefix("ws-c")
                .and_then(|s| s.split_once('.'))
                .is_some_and(|(turn, _)| {
                    turn.len() == 16 && turn.bytes().all(|b| b.is_ascii_hexdigit())
                }),
            !self.before.contains(&stopped.sortie),
            stopped.fresh && self.actor.as_deref().is_none_or(|owner| actor == owner),
        )
    }
}

pub(super) fn supervise(group: &Path, argv: &[&str]) -> Result<()> {
    use std::io::Write;
    #[cfg(target_os = "linux")]
    rustix::thread::set_no_new_privs(true)?;
    let staged = group.with_extension("group-new");
    let mut file = fs::File::create(&staged)?;
    write!(file, "{}", std::process::id())?;
    file.sync_all()?;
    fs::rename(staged, group)?;
    let status = match std::process::Command::new(argv[0])
        .args(&argv[1..])
        .status()
    {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("Cannot launch {}: {error}", argv[0]);
            127
        }
    };
    std::process::exit(status);
}

pub(super) fn owner(cli: &str) -> Result<String> {
    owner_with(cli, &Host)
}

fn owner_with(cli: &str, observe: &dyn Observe) -> Result<String> {
    Ok(format!(
        "cron2-{}:{}:{cli}:{pid}",
        observe.boot()?,
        observe.start()?,
        pid = std::process::id()
    ))
}

pub(super) fn starting(
    tree: &Path,
    token: &str,
    owner: &str,
    handed: (&str, &str, &str),
    before: &[String],
    log: &Path,
) -> Result<()> {
    starting_with(tree, token, owner, (Some(handed), before), log, &Host)
}

fn starting_with(
    tree: &Path,
    token: &str,
    owner: &str,
    (handed, before): (Option<(&str, &str, &str)>, &[String]),
    log: &Path,
    observe: &dyn Observe,
) -> Result<()> {
    let boot = observe.boot()?;
    let start = observe.start()?;
    let path = wake_files::marker(tree)?;
    let group = wake_files::group_file(tree)?;
    if group.exists()
        && wake_files::record(&json!({"tree":tree,"token":token,"owner":owner})).is_some()
    {
        return Err("Slot retains an earlier cron process marker".into());
    }
    wake_files::remove(&group)?;
    let staged = path.with_extension("new");
    let mut file = fs::File::create(&staged)?;
    use std::io::Write;
    let record = json!({"token":token,"owner":owner,"boot":boot,"start":start,"phase":"starting",
        "handed":handed.map(|h|h.0),"sortie":handed.map(|h|h.1),"actor":handed.map(|h|h.2),
        "before":before,"log":log});
    write!(file, "{record}")?;
    file.sync_all()?;
    fs::rename(staged, path)?;
    Ok(())
}

#[cfg(test)]
pub(super) fn spawned(tree: &Path, pid: u32) -> Result<()> {
    fs::write(wake_files::group_file(tree)?, pid.to_string())?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Recovery {
    pub released: Vec<String>,
    pub saved: Vec<Value>,
    pub held: Vec<Value>,
    pub live: usize,
    pub unknown: usize,
    pub pending: usize,
    pub covers: Vec<Cover>,
}

impl Recovery {
    pub(super) fn quiet(&self, stopped: &Stopped, actor: &Value) -> bool {
        let covered = |unknown| {
            self.covers
                .iter()
                .any(|c| c.unknown == unknown && c.covers(stopped, actor))
        };
        super::generated::cron_quiet(covered(false), covered(true))
    }

    pub(super) fn free(&self, board: &Value) -> Value {
        let unknown = self.covers.iter().any(|c| c.sortie.is_none());
        let held: BTreeSet<_> = board["journal"]["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|task| {
                let current = task["current_sortie"].as_str()?;
                self.covers
                    .iter()
                    .any(|c| c.sortie.is_none() || c.names(current))
                    .then_some(task["id"].as_str()?)
            })
            .collect();
        let mut free = board.clone();
        for row in free["selection"].as_array_mut().into_iter().flatten() {
            let task = row["task"].as_str().unwrap_or_default();
            if row["candidate"] == true
                && ((unknown && row["phase"] != "ready") || held.contains(task))
            {
                row["candidate"] = false.into();
                row["blocked"] = json!([{"code": "start_held"}]);
            }
        }
        free
    }
}

const PENDING: std::time::Duration = std::time::Duration::from_secs(300);

#[derive(Debug, PartialEq)]
pub(super) enum Disposition {
    Released { saved: Option<String> },
    Live { pending: bool, cover: Option<Cover> },
    Kept(String),
    Unknown(String),
}

fn dispose(slot: &Value, observe: &dyn Observe) -> Disposition {
    match recover_slot(slot, observe) {
        Ok(disposition) => disposition,
        Err(reason) => Disposition::Unknown(reason.to_string()),
    }
}

pub(super) fn settle(token: &str) -> Result<Disposition> {
    settle_with(token, &Host)
}

fn settle_with(token: &str, observe: &dyn Observe) -> Result<Disposition> {
    let inventory = slots::list()?;
    let found = cron_slots(&inventory)?.find(|slot| slot["token"] == token);
    Ok(found.map_or(Disposition::Released { saved: None }, |slot| {
        dispose(slot, observe)
    }))
}

fn cron_slots(inventory: &Value) -> Result<impl Iterator<Item = &Value>> {
    Ok(inventory["slots"]
        .as_array()
        .ok_or("Slot list is unreadable")?
        .iter()
        .filter(|s| s["owner"].as_str().is_some_and(|o| o.starts_with("cron2-"))))
}

pub(super) fn recover() -> Result<Recovery> {
    recover_with(&Host)
}

fn recover_with(observe: &dyn Observe) -> Result<Recovery> {
    let inventory = slots::list()?;
    let mut recovery = Recovery::default();
    for slot in cron_slots(&inventory)? {
        let token = slot["token"].as_str().unwrap_or("unknown");
        match dispose(slot, observe) {
            Disposition::Released { saved } => {
                recovery.released.push(token.to_owned());
                if let Some(branch) = saved {
                    recovery
                        .saved
                        .push(json!({"token": token, "branch": branch}));
                }
            }
            Disposition::Live { pending, cover } => {
                recovery.live += 1;
                if let Some(cover) = cover {
                    recovery.pending += usize::from(pending);
                    recovery.covers.push(cover);
                }
                recovery.held.push(
                    json!({"token": token, "state": "live", "reason": "still has a live process"}),
                );
            }
            Disposition::Kept(reason) => recovery
                .held
                .push(json!({"token": token, "state": "kept", "reason": reason})),
            Disposition::Unknown(reason) => {
                recovery.unknown += 1;
                recovery.covers.push(Cover {
                    unknown: true,
                    ..Cover::default()
                });
                recovery
                    .held
                    .push(json!({"token": token, "state": "unknown", "reason": reason}));
            }
        }
    }
    Ok(recovery)
}

fn ended(observe: &dyn Observe, boot: &str, group: Option<i32>) -> Result<(bool, bool, bool)> {
    let same_boot = boot == observe.boot()?;
    let group_busy = match group {
        Some(group) if same_boot => observe.group_live(group)?,
        _ => false,
    };
    let gone = !group_busy && (!same_boot || group.is_some());
    Ok((same_boot, group_busy, gone))
}

fn busy(
    observe: &dyn Observe,
    tree: &Path,
    boot: &str,
    start: u64,
    group: Option<i32>,
) -> Result<(bool, bool)> {
    let (same_boot, group_busy, gone) = ended(observe, boot, group)?;
    let tree_busy = !group_busy && observe.tree_busy(tree, if same_boot { start } else { 0 })?;
    Ok((!super::generated::cron_release(group_busy, tree_busy), gone))
}

struct Turn<'a> {
    token: &'a str,
    tree: &'a Path,
    boot: &'a str,
    start: u64,
    group: Option<i32>,
    record: Value,
}

fn turn(slot: &Value) -> Result<Turn<'_>> {
    let owner = slot["owner"].as_str().ok_or("Cron slot has no owner")?;
    let token = slot["token"].as_str().ok_or("Cron slot has no token")?;
    let tree = Path::new(slot["tree"].as_str().ok_or("Cron slot has no tree")?);
    let path = wake_files::marker(tree)?;
    let mut parts = owner.trim_start_matches("cron2-").split(':');
    let boot = parts.next().ok_or("Cron owner has no boot identity")?;
    let start: u64 = parts
        .next()
        .ok_or("Cron owner has no start time")?
        .parse()?;
    let cli = parts.next().filter(|part| !part.is_empty());
    let _nonce = parts.next();
    let named_cli = cli.is_some() && parts.next().is_none();
    let record: Option<Value> = match fs::read(&path) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let stale = record.as_ref().is_some_and(|r| r["token"] != token);
    let record = match record.filter(|_| !stale) {
        Some(record) => record,
        None if !named_cli || (!stale && wake_files::group_file(tree)?.exists()) => {
            return Err(format!("Cron slot {token} has uncertain ownership").into());
        }
        None => json!({"owner":owner,"token":token,"phase":"starting","boot":boot,"start":start}),
    };
    if record["owner"] != owner
        || record["token"] != token
        || record["phase"] != "starting"
        || record["boot"] != boot
        || record["start"] != start
    {
        return Err(format!("Cron slot {token} has uncertain ownership or launch state").into());
    }
    let group = wake_files::group_file(tree)?;
    let process_group = match fs::read_to_string(&group) {
        Ok(_) if stale => None,
        Ok(pid) => Some(
            Some(pid.trim().parse::<i32>()?)
                .filter(|group| *group > 0)
                .ok_or("Cron group record names no process group")?,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    Ok(Turn {
        token,
        tree,
        boot,
        start,
        group: process_group,
        record,
    })
}

fn recover_slot(slot: &Value, observe: &dyn Observe) -> Result<Disposition> {
    let Turn {
        token,
        tree,
        boot,
        start,
        group,
        record,
    } = turn(slot)?;
    let (held, gone) = busy(observe, tree, boot, start, group)?;
    if held {
        let cover = (!gone).then(|| Cover::read(&record));
        let pending = !record["sortie"].is_string()
            && fs::metadata(wake_files::marker(tree)?)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|written| written.elapsed().ok())
                .is_some_and(|age| age < PENDING);
        return Ok(Disposition::Live { pending, cover });
    }
    let name = record["handed"].as_str().unwrap_or(token);
    Ok(
        match slots::release_preserving(token, &format!("{name}-{token}")) {
            Ok(saved) => {
                wake_files::remove_all(tree)?;
                Disposition::Released { saved }
            }
            Err(reason) => Disposition::Kept(reason.to_string()),
        },
    )
}

#[cfg(test)]
#[path = "cron_recovery_tests.rs"]
mod tests;
