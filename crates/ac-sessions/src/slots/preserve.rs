use super::git::git;
use crate::slots::Result;
use std::path::Path;

pub fn preserve(tree: &Path, name: &str) -> Result<Option<String>> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let branch = format!("saved/{name}-{stamp}");
    git(tree, &["checkout", "--quiet", "-B", &branch])?;
    git(tree, &["add", "-A", "--", ".", ":(exclude).worker"])?;
    let message = format!("Preserve unsaved work of {name}");
    git(
        tree,
        &[
            "-c",
            "user.name=ac",
            "-c",
            "user.email=ac@localhost",
            "commit",
            "--quiet",
            "--no-verify",
            "--allow-empty",
            "-m",
            &message,
        ],
    )?;
    Ok(Some(branch))
}
