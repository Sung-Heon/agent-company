use std::path::Path;

pub(in crate::workspace) fn in_a_child(run: impl FnOnce(&Path)) {
    let dir = tempfile::tempdir().unwrap();
    if std::env::var_os("AC_LOOP_FIXTURE").is_some() {
        return run(dir.path());
    }
    let test = std::thread::current();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test.name().unwrap(), "--nocapture"])
        .env("AC_LOOP_FIXTURE", "1")
        .env("AC_REPOSITORIES", dir.path().join("repositories.json"))
        .env("AC_SLOTS", dir.path().join("slots"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && said.contains("1 passed"),
        "{child:?}"
    );
}

pub(in crate::workspace) fn repository(root: &Path) {
    let user = ["-c", "user.name=T", "-c", "user.email=fixture"];
    let commit = ["commit", "--quiet", "--allow-empty", "-m", "First"];
    let commit = [&["-C", "repo"], &user[..], &commit].concat();
    for args in [&["init", "--quiet", "repo"][..], &commit] {
        let mut git = std::process::Command::new("git");
        assert!(git.current_dir(root).args(args).status().unwrap().success());
    }
}
