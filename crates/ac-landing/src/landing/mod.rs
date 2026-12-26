mod absence;
mod arrival;
mod block;
pub mod board;
pub mod checks;
mod evidence;
pub mod external;
pub mod generated;
pub mod github;
mod github_publish;
pub mod handoff;
pub mod installer;
pub mod manual;
pub mod notice;
pub mod repair;
mod rerun;
pub mod retire;
pub mod screens;
pub mod serial;
pub mod share;
mod stale;
pub mod step;
pub mod supervisor;
#[cfg(test)]
mod tests;

use crate::{Result, journal::oid, types::Request};
use ac_agents::runner::{
    self, bounded, bounded_diagnostic_for, bounded_for, bounded_nested, bounded_nested_limit,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs::OpenOptions, path::Path};

/// The controller must obtain these from the currently delivered report, never from HEAD or prose.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub task: String,
    pub report: String,
    pub commit: String,
}

fn queue_blocked(check: &Value) -> bool {
    block::parked(check)
}

#[derive(Clone, Copy)]
pub struct Application<'a> {
    pub root: &'a Path,
    pub execute: fn(&Connection, &Path, &Request, &str) -> Result<Value>,
    pub stage: screens::Stage,
}

struct LandingLock(std::fs::File);

impl Drop for LandingLock {
    fn drop(&mut self) {
        // A concurrent fork can retain the open file description until exec.
        // End this pass's lock even while that duplicate remains open.
        let _ = self.0.unlock();
    }
}

fn lock_file(store: &Path) -> Result<std::fs::File> {
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(store.join("landing.lock"))?)
}

fn lock(store: &Path) -> Result<LandingLock> {
    let lock = lock_file(store)?;
    lock.try_lock()
        .map_err(|_| "another landing pass holds the store lock")?;
    Ok(LandingLock(lock))
}
