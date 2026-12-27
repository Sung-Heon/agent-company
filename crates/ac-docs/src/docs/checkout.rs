use std::{path::Path, process::Command};

pub(super) fn generated(name: &str) -> bool {
    name.rsplit('/').next() == Some("generated.rs")
        || super::outputs_generated::OUTPUTS.contains(&name)
        || (name.ends_with(".tla") && name.contains("/spec/generated/"))
}

pub(super) fn git_output(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        None
    }
}
