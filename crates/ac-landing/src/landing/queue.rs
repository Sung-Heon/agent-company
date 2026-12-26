use super::{
    Result, generated,
    github_publish::{REPO, remote_matches},
};
use crate::{
    authority,
    journal::{store, types::Evidence},
    repositories,
};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::Value;
use std::{env, path::PathBuf};

pub fn enabled() -> bool {
    env::var("AC_LANDING_GITHUB_REPO").is_ok_and(|s| s.eq_ignore_ascii_case(REPO))
        && env::var("AC_LANDING_PROVIDER").as_deref() == Ok("builtin:github")
        && env::var("AC_LANDING_GITHUB_SLUG").as_deref() == Ok("ac")
        && env::var("AC_LANDING_MANAGED_INSTALL").as_deref() == Ok("1")
}

pub fn mode(evidence: &[Evidence]) -> Option<String> {
    let mut rows = evidence.iter().filter(|row| row.reference == "ac:queue");
    let mode = rows.next()?;
    rows.next().is_none().then(|| mode.observation.clone())
}

pub fn enters(passed: bool, mode: &Option<String>) -> bool {
    generated::serial_entry(passed, mode.is_some(), mode)
}

pub(super) fn mode_of(report: &Value) -> Option<String> {
    mode(&Vec::deserialize(&report["evidence"]).ok()?)
}

pub(super) fn asks_main(report: &Value) -> bool {
    mode_of(report).as_deref() == Some("decision")
}

pub(super) fn eligible(db: &Connection, report: &Value) -> Result<bool> {
    let mode = mode_of(report);
    if mode.is_none() {
        return Ok(false);
    }
    let passed = store::gate_passed(db, report["id"].as_str().ok_or("Missing report")?)?;
    Ok(enters(passed, &mode))
}

pub(super) fn manages(db: &Connection, actor: &str, task: &str) -> Result<bool> {
    let target = format!("task:{task}");
    let manage = crate::generated::Capability::Manage;
    Ok(authority::find(db, actor, Some(&target), manage)?.is_some())
}

/// Only progress for the current report counts. A repair retires that report too.
pub(super) fn pending(status: Option<&str>) -> bool {
    matches!(status, None | Some("active"))
}

pub struct Scope {
    pub slug: String,
    pub checkout: PathBuf,
}

pub(super) fn scope(db: &Connection) -> Result<Scope> {
    let slug = env::var("AC_LANDING_GITHUB_SLUG")
        .map_err(|_| "Set AC_LANDING_GITHUB_SLUG to the registered repository")?;
    let checkout = std::fs::canonicalize(
        env::var_os("AC_LANDING_GITHUB_CHECKOUT").ok_or("Set AC_LANDING_GITHUB_CHECKOUT")?,
    )?;
    if repositories::checkout(&slug).as_deref() != Some(checkout.as_path()) {
        return Err("GitHub checkout must match the configured repository mapping".into());
    }
    let record: Option<String> = db
        .query_row(
            "SELECT document FROM workspace_repositories WHERE slug=?1",
            [&slug],
            |r| r.get(0),
        )
        .optional()?;
    let record: Value =
        serde_json::from_str(&record.ok_or("GitHub repository slug is not registered")?)?;
    if let Some(remote) = record["remote"].as_str() {
        let repo = env::var("AC_LANDING_GITHUB_REPO")?;
        if !remote_matches(remote, &repo) {
            return Err("Registered repository remote does not match GitHub provider".into());
        }
    }
    Ok(Scope { slug, checkout })
}
