use super::git::git;
use crate::slots::Result;
use std::path::Path;

pub(super) fn preserve(tree: &Path, name: &str) -> Result<String> {
    if super::git::tree_has_tracked_worker(tree)? {
        return Err("Cannot preserve a tree with tracked .worker files".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let label = name.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
    let branch = format!("saved/{label}-{stamp}");
    let snapshot = || -> Result<_> {
        let tracked = git(tree, &["ls-files", "--stage", "-z"])?;
        if tracked
            .split(|b| *b == 0)
            .any(|e| e.starts_with(b"160000 "))
        {
            return Err("Keep the slot to preserve a nested repository".into());
        }
        git(tree, &["write-tree"])
    };
    let index = snapshot()?;
    let head = git(tree, &["rev-parse", "HEAD^{tree}"])?;
    let local = |args: &[&str]| {
        let config = [
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=ac",
            "-c",
            "user.email=ac@localhost",
        ];
        git(tree, &[config.as_slice(), args].concat())
    };
    local(&["checkout", "--quiet", "-b", &branch])?;
    let message = format!("Preserve unsaved work of {name}");
    let commit = || local(&["commit", "--quiet", "--allow-empty", "-m", &message]);
    if index != head {
        commit()?;
    }
    git(tree, &["add", "-A", "--", ".", ":(exclude).worker"])?;
    if snapshot()? != index || index == head {
        commit()?;
    }
    Ok(branch)
}
