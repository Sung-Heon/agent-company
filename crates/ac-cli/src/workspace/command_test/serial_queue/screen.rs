use super::{Queue, arrival, git, helpers::diagnostic};
use crate::server::server_tools;
use serde_json::Value;
use std::{fs, path::Path, process::Command};

pub(crate) fn photos_and_link(root: &Path) {
    let photos = root.join("photos");
    fs::create_dir_all(&photos).unwrap();
    for (size, w, h) in [("390x844-touch", 390, 844), ("1280x800", 1280, 800)] {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![0; (3 * w * h) as usize])
            .unwrap();
        for page in [
            "level0",
            "repository",
            "goal-board",
            "postit",
            "files",
            "links",
        ] {
            fs::write(photos.join(format!("{page}-{size}.png")), &data).unwrap();
        }
    }
    let link = root.join("screen-ac");
    if !link.exists() {
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ac"), link).unwrap();
    }
}

const DEFECT: &str = "product observation";
const UNAVAILABLE: &str = "capture unavailable";
const PRIVATE: &str =
    "TOKEN=fixture_private_123\nfixture build unavailable: missing web dependency";

#[test]
fn a_comparison_tells_a_broken_candidate_from_a_capture_that_could_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().canonicalize().unwrap();
    let repo = &root.join("builtin-checkout");
    arrival::setup(root, repo);
    let git = |args: &[&str]| git(repo, args);
    git(&["switch", "-qc", "second"]);
    fs::write(repo.join("web/second"), "").unwrap();
    git(&["add", "web/second"]);
    git(&["commit", "-qm", "second"]);
    git(&["switch", "-q", "main"]);
    let parents = ["-p", "main", "-p", "second", "-m", "merge"];
    let merge = git(&[&["commit-tree", "second^{tree}"][..], &parents].concat());
    photos_and_link(root);
    let captures = repo.join(".git/ac-screens");
    let held = [1, 2, 3, 4].map(|i| i.to_string().repeat(40));
    for name in &held {
        fs::create_dir_all(captures.join(name)).unwrap();
        fs::write(captures.join(name).join("screens.json"), name).unwrap();
    }
    let path = std::env::join_paths([root.join("builtin-bin"), server_tools(root)]).unwrap();
    let screens = |mode: &str| {
        fs::write(root.join("output-mode"), mode).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ac"));
        let done = command
            .args(["worker", "screens", &merge])
            .current_dir(repo)
            .env_clear()
            .env("PATH", &path)
            .env("HOME", root)
            .env("XDG_STATE_HOME", root.join("state"))
            .env("SERIAL_FIXTURE", root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        let said = [done.stdout, done.stderr].map(|bytes| String::from_utf8(bytes).unwrap());
        (done.status.success(), said.concat())
    };
    let evidence = captures.join(&merge);
    let marker = captures.join(format!("{merge}.invalid.json"));
    for (mode, outcome, cause) in [
        ("noop", DEFECT, "index.html could not be read"),
        (
            "baseline-empty-rule",
            DEFECT,
            "level0 390x844-touch: no-horizontal-overflow",
        ),
        ("unmeasured", DEFECT, "exited without measurements"),
        ("candidate-exit", DEFECT, "exit status: 23"),
        ("candidate-exit-ready", DEFECT, "exit status: 23"),
        ("candidate-exit-key", DEFECT, "exit status: 23"),
        ("candidate-partial", DEFECT, "EOF"),
        (
            "malformed-after",
            DEFECT,
            "Invalid captured photograph level0-1280x800.png",
        ),
        (
            "launch-error",
            UNAVAILABLE,
            "Cannot launch disposable server",
        ),
        (
            "baseline-exit",
            UNAVAILABLE,
            "Baseline capture unavailable\n(environment unavailable)",
        ),
        (
            "baseline-empty",
            UNAVAILABLE,
            "Baseline capture unavailable",
        ),
        ("idle-driver", UNAVAILABLE, "exited without measurements"),
        ("build", UNAVAILABLE, PRIVATE),
    ] {
        let (captured, said) = screens(mode);
        assert_eq!(captured, outcome == UNAVAILABLE, "{mode}: {said}");
        let saved = evidence.join("screens.json");
        assert_ne!(saved.exists(), marker.exists(), "{mode}");
        let record = if captured { &saved } else { &marker };
        let record: Value = serde_json::from_slice(&fs::read(record).unwrap()).unwrap();
        assert_eq!(record["outcome"], outcome, "{mode}");
        assert_eq!(record["retained"] == "before", mode == "launch-error");
        let reason = record["reason"].as_str().unwrap();
        let shown = format!("{said}{reason}");
        assert!(
            PRIVATE.lines().all(|line| !shown.contains(line)),
            "{mode}: {shown}"
        );
        let mut told = reason.to_owned();
        if reason.contains("raw output stays on this host") {
            told += &diagnostic(repo, reason);
        }
        assert!(
            cause.lines().all(|line| told.contains(line)),
            "{mode}: {told}"
        );
        assert!(!mode.starts_with("candidate-exit") || told.contains("candidate defect"));
        if captured {
            fs::remove_dir_all(&evidence).unwrap();
        } else {
            fs::remove_file(&marker).unwrap();
        }
    }
    for mode in ["product-observation", "launch-error"] {
        let (captured, said) = screens(mode);
        assert!(!captured && !evidence.exists(), "{mode}: {said}");
        let observed = fs::read_to_string(&marker).unwrap();
        assert!(
            diagnostic(repo, &observed).contains("expected region missing"),
            "{mode}"
        );
    }
    assert!(screens("cleanup-failure").0);
    let saved: Value =
        serde_json::from_slice(&fs::read(evidence.join("screens.json")).unwrap()).unwrap();
    assert_eq!(
        (&saved["merge"], &saved["outcome"]),
        (&merge.into(), &"no visible change".into())
    );
    assert_eq!(saved["photos"].as_array().unwrap().len(), 12);
    assert_eq!(fs::read_dir(&captures).unwrap().count(), 5);
    for name in &held {
        let kept = fs::read_to_string(captures.join(name).join("screens.json")).unwrap();
        assert_eq!(kept, *name);
    }
}

#[test]
fn the_queue_captures_a_defect_again_and_rereads_verify_after_the_capture() {
    let (q, commits) = Queue::single(&["manual", "second+web/second"], "none");
    let lane = q.publish("second", &commits[0], 7);
    let (merged, _) = q.merge_of(&lane);
    q.judge(&lane, "pass");
    photos_and_link(&q.root);
    fs::write(q.root.join("output-mode"), "product-observation").unwrap();
    git(
        &q.repo,
        &["push", "origin", &format!("+{merged}:refs/pull/7/merge")],
    );
    q.verify(&lane);
    let captures = q.repo.join(".git/ac-screens");
    let unsent = || {
        q.untouched();
        assert!(!q.exists("SELECT 1 FROM landing_install_fence"));
    };
    q.logged(&format!("Screen comparison for {merged} failed"));
    unsent();
    assert!(captures.join(format!("{merged}.invalid.json")).exists());
    assert!(!captures.join(&merged).exists());
    fs::write(q.root.join("paused"), r#"{"workflow_runs":[]}"#).unwrap();
    fs::write(q.root.join("output-mode"), "").unwrap();
    q.logged(&format!(
        "No Verify pull_request run found for {}",
        lane.head
    ));
    assert!(captures.join(&merged).join("screens.json").exists());
    unsent();
    q.verify(&lane);
    q.wait("merge after a fresh Verify", || q.sent().is_some());
}

#[cfg(unix)]
pub(super) fn restore_partial_cleanup(repo: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let root = repo.join(".git/ac-screen-work");
    let mut pending = vec![root];
    let mut directories = Vec::new();
    while let Some(path) = pending.pop() {
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        directories.push(path);
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(entry.path());
            }
        }
    }
    for directory in directories.into_iter().rev() {
        let _ = fs::set_permissions(&directory, fs::Permissions::from_mode(0o700));
    }
}

#[cfg(not(unix))]
pub(super) fn restore_partial_cleanup(_repo: &Path) {}
