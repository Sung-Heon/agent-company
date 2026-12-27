use super::*;
use crate::slots::line;
use std::{fs, process::Command};

#[test]
fn landing_reads_its_own_checkout_when_the_caller_names_another_repository() {
    let elsewhere = tempfile::tempdir().unwrap();
    line(elsewhere.path(), &["init", "-q"]).unwrap();
    let tests = [
        "a_worker_ref_makes_another_machines_commit_available",
        "an_advanced_main_rebuilds_the_report_while_a_conflict_or_a_replaced_main_holds_it",
    ];
    for test in tests {
        let output = Command::new(std::env::current_exe().unwrap())
            .arg(test)
            .env("GIT_DIR", elsewhere.path().join(".git"))
            .env("GIT_WORK_TREE", elsewhere.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }
}

#[test]
fn a_second_reservation_never_replaces_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let hold = dir.path().join("hold");
    reserve(&hold, "first").unwrap();
    assert!(reserve(&hold, "second").is_err());
    assert_eq!(fs::read_to_string(hold).unwrap(), "first\n");
}

#[test]
fn a_worker_ref_makes_another_machines_commit_available() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let origin = root.join("origin");
    let author = root.join("author");
    let primary = root.join("primary");
    let git = |repo: &Path, args: &[&str]| line(repo, args).unwrap();
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let clone = |to: &Path| {
        let (from, to) = (origin.to_str().unwrap(), to.to_str().unwrap());
        git(root, &["clone", "-q", from, to]);
    };
    clone(&author);
    git(&author, &["config", "user.name", "Worker"]);
    git(
        &author,
        &["config", "user.email", concat!("worker@", "example.test")],
    );
    let push = |branch: &str| {
        git(&author, &["checkout", "-qB", branch]);
        git(&author, &["commit", "-q", "--allow-empty", "-m", branch]);
        git(&author, &["push", "-q", "origin", branch]);
        git(&author, &["rev-parse", "HEAD"])
    };
    push("main");
    clone(&primary);
    let commit = push("worker/remote");
    let missing = format!("{commit}^{{commit}}");
    assert!(
        !command(&primary)
            .args(["cat-file", "-e", &missing])
            .status()
            .unwrap()
            .success()
    );
    ensure_commit(&primary, &commit).unwrap();
    assert!(present(&primary, &commit));
    assert!(ensure_commit(&primary, "HEAD").is_ok());
    assert!(ensure_commit(&primary, &"3".repeat(40)).is_err());
}
