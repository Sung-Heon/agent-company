use super::{Result, worker::handoff_branch};
use crate::journal::{store::load, types::Task};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn rev_parse(checkout: &Path, reference: &str) -> Option<String> {
    crate::slots::line(checkout, &["rev-parse", "--verify", "--quiet", reference]).ok()
}

pub(super) fn check(checkout: &Path, actor: &str, task: &str, commit: &str) -> Result<()> {
    if !crate::journal::oid(commit) {
        return Err(
            format!("Report commit {commit} must be a full lowercase Git object ID").into(),
        );
    }
    let _ = super::landing::checkout::ensure_commit(checkout, commit);
    let Some(resolved) = rev_parse(checkout, &format!("{commit}^{{commit}}")) else {
        return Err(format!(
            "Report commit {commit} does not resolve to a commit in this repository"
        )
        .into());
    };
    let refreshed = crate::workspace::landing::checkout::fetch_worker_refs(
        checkout,
        std::time::Duration::from_secs(10),
    )
    .is_ok();
    let tips = |branch: &str| {
        ["remotes/origin", "heads"].map(|at| rev_parse(checkout, &format!("refs/{at}/{branch}")))
    };
    let exists = |branch: &str| tips(branch).iter().any(Option::is_some);
    let task_branch = handoff_branch(actor, task);
    let session_branch = format!("worker/{actor}");
    let branch = if exists(&task_branch) || !exists(&session_branch) {
        &task_branch
    } else {
        &session_branch
    };
    let [shared, local] = tips(branch);
    if [shared.filter(|_| refreshed), local].contains(&Some(resolved)) {
        return Ok(());
    }
    if exists(branch) {
        return Err(format!(
            "Report commit {commit} must equal the {branch} tip; push your commit to {task_branch} and never move another member's branch"
        )
        .into());
    }
    Err(format!(
        "Report commit {commit} requires an existing {task_branch} branch tip; push it there"
    )
    .into())
}

pub(super) fn validate(
    root: &Path,
    db: &Connection,
    actor: &str,
    task: &str,
    commit: Option<&str>,
) -> Result<()> {
    let Some(commit) = commit else {
        return Ok(());
    };
    if cfg!(debug_assertions) && root.join("report-commit-fixture").exists() {
        return Ok(());
    }
    let found = load(db, "SELECT document FROM tasks WHERE id=?1", task)
        .map_err(|error| format!("Report task {task} cannot be validated: {error}"))?;
    check(&checkout(db, &found)?, actor, task, commit)
}

fn checkout(db: &Connection, task: &Value) -> Result<PathBuf> {
    let slug = super::repositories::task_repository(db, task)?;
    super::repositories::checkout(&slug).ok_or_else(|| {
        format!("Report repository {slug} has no checkout to validate its commit").into()
    })
}

pub(super) fn left_out(
    db: &Connection,
    task: &str,
    kind: &str,
    commit: Option<&str>,
) -> Result<String> {
    let task: Task = load(db, "SELECT document FROM tasks WHERE id=?1", task)?;
    let Some(by) = task.saved() else {
        return Ok(String::new());
    };
    let saved = by.commit.as_deref().unwrap_or_default();
    let missing = format!("\n\nThis {kind} does not include saved commit {saved}.");
    let Some(commit) = commit else {
        return Ok(missing);
    };
    if commit == saved || Some(&by.sortie) == task.current_sortie.as_ref() {
        return Ok(String::new());
    }
    let read = checkout(db, &json!(task))
        .and_then(|at| super::landing::checkout::ensure_commit(&at, commit).map(|()| at));
    let contains = ["merge-base", "--is-ancestor", saved, commit];
    Ok(match read {
        Ok(at) if crate::slots::line(&at, &contains).is_ok() => String::new(),
        Ok(_) => missing,
        Err(_) => format!(
            "\n\nCommit {commit} could not be read, so nobody checked that it includes saved commit {saved}."
        ),
    })
}

#[cfg(test)]
#[path = "report_commit_tests.rs"]
mod tests;
