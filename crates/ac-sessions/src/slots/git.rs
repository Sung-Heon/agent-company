use super::Result;
use std::{path::Path, process::Command};

pub(super) fn git(directory: &Path, args: &[&str]) -> Result<Vec<u8>> {
    git_logged(&crate::host_output::directory(), directory, args)
}

pub(super) fn tree_has_tracked_worker(tree: &Path) -> Result<bool> {
    let out = git(tree, &["ls-files", "--", ".worker"])?;
    Ok(!String::from_utf8_lossy(&out).trim().is_empty())
}

pub fn line(directory: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git(directory, args)?)?.trim().to_owned())
}
pub(crate) fn shared(directory: &Path) -> Result<String> {
    line(
        directory,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
}

fn git_step(args: &[&str]) -> &'static str {
    match args.first().copied() {
        Some("branch") => "git branch",
        Some("cat-file") => "git cat-file",
        Some("checkout") => "git checkout",
        Some("clean") => "git clean",
        Some("clone") => "git clone",
        Some("diff") => "git diff",
        Some("for-each-ref") => "git for-each-ref",
        Some("ls-files") => "git ls-files",
        Some("merge") => "git merge",
        Some("merge-base") => "git merge-base",
        Some("rev-parse") => "git rev-parse",
        Some("show") => "git show",
        Some("status") => "git status",
        Some("worktree") => "git worktree",
        _ => "git",
    }
}

pub fn command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(directory)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

pub fn git_logged(logs: &Path, directory: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = command(directory).args(args).env("LC_ALL", "C").output()?;
    if !output.status.success() {
        let heading = format!("git {} in {}\n", args.join(" "), directory.display());
        let raw = [output.stdout, output.stderr].concat();
        let step = git_step(args);
        let failure =
            crate::host_output::HostFailure::keep(logs, step, output.status.code(), &heading, &raw);
        return Err(failure.into());
    }
    Ok(output.stdout)
}
