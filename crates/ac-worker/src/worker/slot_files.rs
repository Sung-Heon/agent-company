//! The files a start leaves in its slot, and the claim they belong to.
use super::{Result, overlord};
use crate::slots;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const CONTROL: &str = ".ac";

/// The path survives slot reuse. A delayed reply must still belong to this claim.
pub(super) fn write(token: &str, path: PathBuf, value: impl AsRef<[u8]>) -> Result<()> {
    Ok(slots::with_claim(token, |_| fs::write(path, value))??)
}

pub(super) fn markers(token: &str, files: &Path) -> Result<(Option<String>, bool, Option<String>)> {
    let status = exit_status(files);
    let marked = fs::read_to_string(files.join("exit")).is_ok();
    let child = fs::read_to_string(files.join("agent"))
        .ok()
        .filter(|_| status.is_none());
    // Validate after the reads, including held's worker record, without locking over I/O.
    slots::with_claim(token, |_| (status, marked, child))
}
// Older workers wrote exit records next to their own evidence. Only accept the
// three forms written by enter, so an unrelated file cannot hide a live child.
pub(super) fn exit_status(files: &Path) -> Option<String> {
    fs::read_to_string(files.join("status")).ok().filter(|s| {
        s.parse::<i32>().is_ok_and(|code| code.to_string() == *s)
            || s == "signal"
            || s.starts_with("not started: ")
    })
}

/// Launch adapters use the canonical checkout or its parent. Both belong to the slot.
pub(super) fn launch_dir(tree: &Path, cwd: &str) -> bool {
    let dir = Path::new(cwd);
    dir == tree || tree.parent() == Some(dir)
}

/// A worker already running during upgrade keeps its original control directory.
pub(super) fn control(tree: &Path) -> std::io::Result<PathBuf> {
    let work = tree.join(".worker");
    let private = work.join(CONTROL);
    if private.is_dir() && private.join("worker.json").try_exists()? {
        Ok(private)
    } else {
        Ok(work)
    }
}

pub(super) fn held(name: &str) -> Result<(String, PathBuf, PathBuf, Value)> {
    let slots = slots::list()?;
    let mut all = slots["slots"].as_array().into_iter().flatten();
    let slot = all.find(|slot| slot["owner"] == name);
    let slot = slot.ok_or_else(|| format!("No work slot is held for worker {name}"))?;
    let tree = Path::new(slot["tree"].as_str().ok_or("Missing slot checkout")?).canonicalize()?;
    let files = control(&tree)?;
    let record = serde_json::from_slice(&fs::read(files.join("worker.json"))?)?;
    let token = slot["token"].as_str().unwrap_or_default();
    Ok((token.into(), tree, files, record))
}

pub(super) fn live_in_slot(
    base: &str,
    record_cwd: &str,
    tree: &Path,
) -> Result<Option<(String, String)>> {
    let sessions = overlord::sessions(base)?;
    let live = sessions.into_iter().find(|pane| {
        (pane.cwd == record_cwd || launch_dir(tree, &pane.cwd))
            && pane.agent != "shell"
            && !pane.state_approx
    });
    Ok(live.map(|pane| (pane.pane, pane.agent)))
}
