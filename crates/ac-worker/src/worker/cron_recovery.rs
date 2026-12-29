use super::cron_observe::{Host, Observe};
use super::cron_work::Stopped;
use super::{Result, slots, wake_files};
use ac_agents::file_lock::FileLock;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

pub(super) fn lock() -> Result<FileLock> {
    let root = slots::root()?;
    fs::create_dir_all(&root)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("cron.lock"))?;
    Ok(FileLock::wait(file)?)
}

pub(super) fn holding(slot: &Value) -> BTreeSet<String> {
    let tasks: BTreeSet<String> = wake_files::record(slot)
        .and_then(|record| record["handed"].as_str().map(str::to_owned))
        .into_iter()
        .collect();
    let live = turn(slot)
        .and_then(|(boot, _, group)| ended(&Host, &boot, group))
        .map(|(_, _, gone)| !gone)
        .unwrap_or(true);
    if tasks.is_empty() || live {
        tasks
    } else {
        BTreeSet::new()
    }
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Cover {
    pub unknown: bool,
    pub(super) tracked: bool,
    pub(super) named: BTreeSet<String>,
    pub(super) before: BTreeSet<String>,
    pub(super) owner: String,
    pub(super) handed: Option<String>,
    pub(super) actor: Option<String>,
}

impl Cover {
    pub(super) fn covers(&self, stopped: &Stopped) -> bool {
        super::generated::cron_covers(
            false,
            self.tracked,
            self.named.contains(&stopped.task),
            false,
            !self.before.contains(&stopped.sortie),
            stopped.fresh,
        )
    }

    fn read(slot: &Value) -> Self {
        let mut cover = Cover {
            owner: slot["owner"].as_str().unwrap_or_default().to_owned(),
            ..Cover::default()
        };
        let Some(record) = wake_files::record(slot) else {
            return cover;
        };
        cover.tracked = record["sortie"].is_string();
        cover.before = record["before"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|sortie| sortie.as_str().map(str::to_owned))
            .collect();
        cover.handed = record["handed"].as_str().map(str::to_owned);
        cover.actor = record["actor"].as_str().map(str::to_owned);
        cover.named = cover.handed.clone().into_iter().collect();
        cover
    }

    fn observe(&mut self, board: &Value) {
        let prefix = format!("ws-{}", wake_files::prefix(&self.owner));
        for task in board["journal"]["tasks"].as_array().into_iter().flatten() {
            let current = task["current_sortie"].as_str();
            for sortie in task["sorties"].as_array().into_iter().flatten() {
                if !sortie["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with(&prefix))
                {
                    continue;
                }
                self.tracked = true;
                if current == sortie["id"].as_str()
                    && let Some(id) = task["id"].as_str()
                {
                    self.named.insert(id.to_owned());
                }
            }
        }
        if let Some(handed) = &self.handed {
            let current = board["journal"]["tasks"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|task| task["id"] == handed.as_str());
            let Some(task) = current else {
                return;
            };
            let sortie = task["current_sortie"].as_str();
            let owned = sortie.is_some()
                && task["sorties"].as_array().into_iter().flatten().any(|s| {
                    Some(s["id"].as_str()) == Some(sortie)
                        && self
                            .actor
                            .as_deref()
                            .is_none_or(|actor| s["owner"] == actor)
                });
            if !owned {
                self.named.remove(handed);
            }
        }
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
    handed: Option<(&str, &str, &str)>,
    before: &[String],
    log: &Path,
) -> Result<()> {
    starting_with(tree, token, owner, (handed, before), log, &Host)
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
    let (task, sortie, actor) = match handed {
        Some((task, sortie, actor)) => (Some(task), Some(sortie), Some(actor)),
        None => (None, None, None),
    };
    write!(
        file,
        "{}",
        json!({"token":token,"owner":owner,"boot":boot,"start":start,"phase":"starting",
            "handed":task,"sortie":sortie,"actor":actor,"before":before,"log":log})
    )?;
    file.sync_all()?;
    fs::rename(staged, path)?;
    Ok(())
}

#[cfg(test)]
pub(super) fn spawned(tree: &Path, pid: u32) -> Result<()> {
    fs::write(wake_files::group_file(tree)?, pid.to_string())?;
    Ok(())
}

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
    pub(super) fn observe(&mut self, board: &Value) {
        for cover in &mut self.covers {
            cover.observe(board);
        }
    }

    pub(super) fn quiet(&self, stopped: &Stopped) -> bool {
        let covered = |unknown| {
            self.covers
                .iter()
                .any(|c| c.unknown == unknown && c.covers(stopped))
        };
        super::generated::cron_quiet(covered(false), covered(true))
    }

    pub(super) fn free(&self, board: &Value) -> Value {
        let mut free = board.clone();
        for row in free["selection"].as_array_mut().into_iter().flatten() {
            let task = row["task"].as_str().unwrap_or_default();
            let held = self
                .covers
                .iter()
                .any(|c| !c.tracked || c.named.contains(task));
            if held && row["candidate"] == true {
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
    Live { pending: bool, gone: bool },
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
    let slot = inventory["slots"]
        .as_array()
        .ok_or("Slot list is unreadable")?
        .iter()
        .find(|slot| slot["token"] == token);
    Ok(
        match slot.and_then(|slot| Some((slot, slot["owner"].as_str()?))) {
            Some((slot, owner)) if owner.starts_with("cron2-") => dispose(slot, observe),
            _ => Disposition::Released { saved: None },
        },
    )
}

pub(super) fn recover() -> Result<Recovery> {
    recover_with(&Host)
}

fn recover_with(observe: &dyn Observe) -> Result<Recovery> {
    let inventory = slots::list()?;
    let mut recovery = Recovery {
        released: Vec::new(),
        saved: Vec::new(),
        held: Vec::new(),
        live: 0,
        unknown: 0,
        pending: 0,
        covers: Vec::new(),
    };
    for slot in inventory["slots"]
        .as_array()
        .ok_or("Slot list is unreadable")?
    {
        if !(slot["owner"].as_str()).is_some_and(|owner| owner.starts_with("cron2-")) {
            continue;
        }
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
            Disposition::Live { pending, gone } => {
                recovery.live += 1;
                recovery.pending += usize::from(pending && !gone);
                if !gone {
                    recovery.covers.push(Cover::read(slot));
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

fn turn(slot: &Value) -> Result<(String, u64, Option<i32>)> {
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
    Ok((boot.to_owned(), start, process_group))
}

fn recover_slot(slot: &Value, observe: &dyn Observe) -> Result<Disposition> {
    let (boot, start, process_group) = turn(slot)?;
    let token = slot["token"].as_str().ok_or("Cron slot has no token")?;
    let tree = Path::new(slot["tree"].as_str().ok_or("Cron slot has no tree")?);
    let path = wake_files::marker(tree)?;
    let (held, gone) = busy(observe, tree, &boot, start, process_group)?;
    if held {
        let taken = wake_files::record(slot)
            .and_then(|record| record["sortie"].as_str().map(str::to_owned))
            .is_some();
        let pending = !taken
            && fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|written| written.elapsed().ok())
                .is_some_and(|age| age < PENDING);
        return Ok(Disposition::Live { pending, gone });
    }
    let name = wake_files::record(slot)
        .and_then(|record| record["handed"].as_str().map(str::to_owned))
        .unwrap_or_else(|| token.to_owned());
    Ok(match release(token, tree, &format!("{name}-{token}")) {
        Ok(saved) => Disposition::Released { saved },
        Err(reason) => Disposition::Kept(reason.to_string()),
    })
}

fn release(token: &str, tree: &Path, name: &str) -> Result<Option<String>> {
    match slots::release(token, false) {
        Ok(_) => {
            wake_files::remove_all(tree)?;
            Ok(None)
        }
        Err(first) => {
            let saved = slots::preserve(tree, name)?;
            slots::release(token, false)
                .map_err(|second| format!("{first}; after preserving locally: {second}"))?;
            wake_files::remove_all(tree)?;
            Ok(saved)
        }
    }
}

#[cfg(test)]
#[path = "cron_recovery_tests.rs"]
mod tests;
