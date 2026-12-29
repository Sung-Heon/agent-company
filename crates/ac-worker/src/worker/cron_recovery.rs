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

pub(super) fn holding(slot: &Value) -> Option<(String, Cover)> {
    let record = wake_files::record(slot)?;
    let task = record["handed"].as_str()?;
    let gone = turn(slot)
        .and_then(|turn| ended(&Host, turn.boot, turn.group))
        .is_ok_and(|(_, _, gone)| gone);
    (!gone).then(|| (task.to_owned(), Cover::read(&record)))
}

#[derive(Debug, Default, PartialEq, serde::Serialize)]
pub(super) struct Cover {
    pub(super) sortie: Option<String>,
    pub(super) before: BTreeSet<String>,
    pub(super) prefix: String,
    pub(super) actor: Option<String>,
}

impl Cover {
    fn read(record: &Value) -> Self {
        let owner = record["owner"].as_str().unwrap_or_default();
        let text = |value: &Value| value.as_str().map(str::to_owned);
        Self {
            sortie: text(&record["sortie"]).filter(|s| !s.is_empty()),
            actor: text(&record["actor"]),
            prefix: format!("ws-{}", wake_files::prefix(owner)),
            before: record["before"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(text)
                .collect(),
        }
    }

    pub(super) fn names(&self, sortie: &str) -> bool {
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

fn write_marker(path: &Path, extension: &str, value: impl std::fmt::Display) -> Result<()> {
    use std::io::Write;
    let staged = path.with_extension(extension);
    let mut file = fs::File::create(&staged)?;
    write!(file, "{value}")?;
    file.sync_all()?;
    Ok(fs::rename(staged, path)?)
}

pub(super) fn supervise(group: &Path, argv: &[&str]) -> Result<()> {
    #[cfg(target_os = "linux")]
    rustix::thread::set_no_new_privs(true)?;
    write_marker(group, "group-new", std::process::id())?;
    let mut command = std::process::Command::new(argv[0]);
    let status = match command.args(&argv[1..]).status() {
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

fn identity(owner: &str) -> Result<(&str, u64, bool)> {
    let mut parts = owner.trim_start_matches("cron2-").split(':');
    let boot = parts.next().ok_or("Cron owner has no boot identity")?;
    let start: u64 = parts
        .next()
        .ok_or("Cron owner has no start time")?
        .parse()?;
    let cli = parts.next().filter(|part| !part.is_empty());
    let _nonce = parts.next();
    let named_cli = cli.is_some() && parts.next().is_none();
    Ok((boot, start, named_cli))
}

pub(super) fn starting(
    tree: &Path,
    token: &str,
    owner: &str,
    handed: Option<(&str, &str, &str)>,
    before: &[String],
    log: &Path,
) -> Result<()> {
    let (boot, start, _) = identity(owner)?;
    let path = wake_files::marker(tree)?;
    let group = wake_files::group_file(tree)?;
    if group.exists()
        && wake_files::record(&json!({"tree":tree,"token":token,"owner":owner})).is_some()
    {
        return Err("Slot retains an earlier cron process marker".into());
    }
    wake_files::remove(&group)?;
    let record = json!({"token":token,"owner":owner,"boot":boot,"start":start,"phase":"starting",
        "handed":handed.map(|h|h.0),"sortie":handed.map(|h|h.1),"actor":handed.map(|h|h.2),
        "before":before,"log":log});
    write_marker(&path, "new", record)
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
        let live = self.covers.iter().any(|c| c.covers(stopped, actor));
        super::generated::cron_quiet(live, self.unknown > 0)
    }

    pub(super) fn free(&self, board: &Value) -> Value {
        let unknown = self.unknown > 0 || self.covers.iter().any(|c| c.sortie.is_none());
        let held: BTreeSet<_> = board["journal"]["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|task| {
                let current = task["current_sortie"].as_str()?;
                (unknown || self.covers.iter().any(|c| c.names(current)))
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
    recover_slot(slot, observe).unwrap_or_else(|e| Disposition::Unknown(e.to_string()))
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

pub(super) fn cron_owner(name: &str) -> bool {
    name.starts_with("cron2-") && name.contains(':')
}

fn cron_slots(inventory: &Value) -> Result<impl Iterator<Item = &Value>> {
    Ok(inventory["slots"]
        .as_array()
        .ok_or("Slot list is unreadable")?
        .iter()
        .filter(|s| s["owner"].as_str().is_some_and(cron_owner)))
}

pub(super) fn recover() -> Result<Recovery> {
    recover_with(&Host)
}

fn recover_with(observe: &dyn Observe) -> Result<Recovery> {
    let inventory = slots::list()?;
    let mut recovery = Recovery::default();
    for slot in cron_slots(&inventory)? {
        let token = slot["token"].as_str().unwrap_or("unknown");
        let (state, reason) = match dispose(slot, observe) {
            Disposition::Released { saved } => {
                recovery.released.push(token.to_owned());
                if let Some(branch) = saved {
                    recovery
                        .saved
                        .push(json!({"token": token, "branch": branch}));
                }
                continue;
            }
            Disposition::Live { pending, cover } => {
                recovery.live += 1;
                if let Some(cover) = cover {
                    recovery.pending += usize::from(pending);
                    recovery.covers.push(cover);
                }
                ("live", "still has a live process".to_owned())
            }
            Disposition::Kept(reason) => ("kept", reason),
            Disposition::Unknown(reason) => {
                recovery.unknown += 1;
                ("unknown", reason)
            }
        };
        recovery
            .held
            .push(json!({"token": token, "state": state, "reason": reason}));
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
    let (boot, start, named_cli) = identity(owner)?;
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
    let turn = turn(slot)?;
    let (held, gone) = busy(observe, turn.tree, turn.boot, turn.start, turn.group)?;
    let (tree, token, record) = (turn.tree, turn.token, turn.record);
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
    match slots::release_preserving(token, &format!("{name}-{token}")) {
        Ok(saved) => {
            wake_files::remove_all(tree)?;
            Ok(Disposition::Released { saved })
        }
        Err(reason) => Ok(Disposition::Kept(reason.to_string())),
    }
}

#[cfg(test)]
#[path = "cron_recovery_tests.rs"]
mod tests;
