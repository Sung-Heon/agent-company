use super::*;
use std::{
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

fn begin(root: &Path, marked: bool) -> (std::path::PathBuf, String) {
    let owner = owner(ac_agents::worker::TURNS[0].name).unwrap();
    let claim = slots::claim(&root.join("repo"), &owner, "HEAD").unwrap();
    let tree = std::path::PathBuf::from(claim["tree"].as_str().unwrap());
    let token = claim["token"].as_str().unwrap().to_owned();
    if marked {
        starting(&tree, &token, &owner, None, &[], Path::new("/dev/null")).unwrap();
    }
    (tree, token)
}

#[test]
fn subprocess_helper() {
    let Ok(mode) = std::env::var("AC_CRON_RECOVERY_TEST") else {
        return;
    };
    let root = std::path::PathBuf::from(std::env::var_os("AC_CRON_TEST_ROOT").unwrap());
    if mode == "start" {
        let _guard = lock().unwrap();
        let (tree, _) = begin(&root, true);
        let child = Command::new("sleep")
            .arg("3")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        spawned(&tree, child.id()).unwrap();
        std::process::exit(0);
    }
    if [
        "unobservable",
        "unobservable-tree",
        "corrupt",
        "inconsistent",
        "impossible-group",
    ]
    .contains(&mode.as_str())
    {
        let unobservable = Unobservable {
            tree_only: mode == "unobservable-tree",
        };
        let observer: &dyn Observe =
            if mode == "corrupt" || mode == "inconsistent" || mode == "impossible-group" {
                &Fixed
            } else {
                &unobservable
            };
        let _guard = lock().unwrap();
        let owner = owner_with(ac_agents::worker::TURNS[0].name, &Fixed).unwrap();
        let claim = slots::claim(&root.join("repo"), &owner, "HEAD").unwrap();
        let token = claim["token"].as_str().unwrap();
        let tree = Path::new(claim["tree"].as_str().unwrap());
        starting_with(
            tree,
            token,
            &owner,
            (None, &[]),
            Path::new("/dev/null"),
            &Fixed,
        )
        .unwrap();
        let mut child = Command::new("sleep")
            .arg("60")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        spawned(tree, child.id()).unwrap();
        let written = fs::read(wake_files::marker(tree).unwrap()).unwrap();
        let recorded = fs::read(wake_files::group_file(tree).unwrap()).unwrap();
        if mode == "corrupt" {
            fs::write(wake_files::marker(tree).unwrap(), "{").unwrap();
        }
        if mode == "impossible-group" {
            fs::write(wake_files::group_file(tree).unwrap(), "-1").unwrap();
        }
        if mode == "inconsistent" {
            let mut record: Value = serde_json::from_slice(&written).unwrap();
            record["boot"] = json!("other-boot");
            fs::write(wake_files::marker(tree).unwrap(), record.to_string()).unwrap();
        }
        let recovery = recover_with(observer);
        let settled = settle_with(token, observer);
        let running = child.try_wait().unwrap().is_none();
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", &child.id().to_string()])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&state.stdout).trim().to_owned();
        let listed = slots::list().unwrap();
        let kept = (
            wake_files::marker(tree).unwrap().exists(),
            wake_files::group_file(tree).unwrap().exists(),
        );
        child.kill().unwrap();
        child.wait().unwrap();
        let recovery = recovery.unwrap();
        assert!(running, "recovery ended the slot's process group");
        assert!(
            !state.is_empty() && !state.starts_with(['T', 'Z']),
            "recovery stopped the slot's process group: {state:?}"
        );
        assert_eq!(listed["slots"][0]["owner"], owner.as_str(), "{listed}");
        assert_eq!(kept, (true, true), "recovery removed the slot's markers");
        assert!(recovery.released.is_empty(), "{:?}", recovery.released);
        assert_eq!(
            (recovery.live, recovery.unknown, recovery.pending),
            (0, 1, 0)
        );
        assert!(
            !recovery.quiet(&stopped("any", "sortie")),
            "an unknown slot let the wake continue stopped sorties"
        );
        assert_eq!(recovery.held.len(), 1, "{:?}", recovery.held);
        assert_eq!(recovery.held[0]["token"], token);
        assert_eq!(recovery.held[0]["state"], "unknown");
        let reason = recovery.held[0]["reason"].as_str().unwrap();
        assert!(
            reason.contains(match mode.as_str() {
                "corrupt" => "EOF",
                "inconsistent" => "uncertain ownership",
                "impossible-group" => "names no process group",
                _ => "cannot observe",
            }),
            "{reason}"
        );
        assert!(matches!(settled.unwrap(), Disposition::Unknown(_)));
        fs::write(wake_files::marker(tree).unwrap(), written).unwrap();
        fs::write(wake_files::group_file(tree).unwrap(), recorded).unwrap();
        let observed = recover_with(&Fixed).unwrap();
        assert_eq!(observed.released, [token], "{:?}", observed.held);
        assert!(slots::list().unwrap()["slots"][0]["owner"].is_null());
        return;
    }
    if mode == "live-group" {
        let _guard = lock().unwrap();
        let held = recover().unwrap().held;
        assert_eq!(held.len(), 1, "{held:?}");
        assert!(
            slots::list().unwrap()["slots"][0]["owner"]
                .as_str()
                .unwrap()
                .starts_with("cron2-")
        );
        return;
    }
    if mode == "dirty" {
        let _guard = lock().unwrap();
        let (tree, token) = begin(&root, true);
        spawned(&tree, i32::MAX as u32).unwrap();
        fs::write(tree.join("uncommitted"), "keep me").unwrap();
        fs::write(tree.join("untracked"), "new file").unwrap();
        fs::create_dir_all(tree.join(".worker")).unwrap();
        fs::write(tree.join(".worker/secret"), "not work").unwrap();
        let Disposition::Released {
            saved: Some(branch),
        } = settle(&token).unwrap()
        else {
            panic!("a slot with the turn's own edit was not preserved and released");
        };
        assert!(branch.starts_with("saved/"), "{branch}");
        let kept = slots::line(&tree, &["show", &format!("{branch}:uncommitted")]).unwrap();
        assert_eq!(kept, "keep me");
        let added = slots::line(&tree, &["show", &format!("{branch}:untracked")]).unwrap();
        assert_eq!(added, "new file");
        assert!(
            slots::line(
                &tree,
                &["cat-file", "-e", &format!("{branch}:.worker/secret")]
            )
            .is_err()
        );
        assert!(
            slots::line(&tree, &["branch", "-r", "--contains", &branch])
                .unwrap()
                .is_empty()
        );
        assert!(slots::list().unwrap()["slots"][0]["owner"].is_null());
        assert!(recover().unwrap().released.is_empty());
        let (tree, token) = begin(&root, true);
        spawned(&tree, i32::MAX as u32).unwrap();
        fs::write(tree.join("uncommitted"), "keep me").unwrap();
        let git_dir = slots::line(&tree, &["rev-parse", "--absolute-git-dir"]).unwrap();
        let lock = Path::new(&git_dir).join("index.lock");
        fs::write(&lock, "").unwrap();
        assert!(matches!(settle(&token).unwrap(), Disposition::Kept(_)));
        assert!(
            slots::list().unwrap()["slots"][0]["owner"]
                .as_str()
                .unwrap()
                .starts_with("cron2-")
        );
        assert!(tree.join("uncommitted").exists());
        fs::remove_file(lock).unwrap();
        assert!(matches!(
            settle(&token).unwrap(),
            Disposition::Released { saved: Some(_) }
        ));
        assert!(slots::list().unwrap()["slots"][0]["owner"].is_null());
        return;
    }
    if mode == "starting" || mode == "unmarked" {
        let _guard = lock().unwrap();
        begin(&root, mode == "starting");
        assert_eq!(recover().unwrap().released.len(), 1);
        assert!(slots::list().unwrap()["slots"][0]["owner"].is_null());
        return;
    }
    if mode == "recover" {
        let _guard = lock().unwrap();
        assert_eq!(recover().unwrap().released.len(), 1);
        assert!(slots::list().unwrap()["slots"][0]["owner"].is_null());
    }
}

struct Fixed;

impl Observe for Fixed {
    fn boot(&self) -> Result<String> {
        Ok("fixture-boot".to_owned())
    }
    fn start(&self) -> Result<u64> {
        Ok(1)
    }
    fn group_live(&self, _group: i32) -> Result<bool> {
        Ok(false)
    }
    fn tree_busy(&self, _tree: &Path, _since: u64) -> Result<bool> {
        Ok(false)
    }
}

struct Unobservable {
    tree_only: bool,
}

impl Observe for Unobservable {
    fn boot(&self) -> Result<String> {
        if self.tree_only {
            return Fixed.boot();
        }
        Err("fixture host cannot observe processes".into())
    }
    fn start(&self) -> Result<u64> {
        Err("fixture host cannot observe processes".into())
    }
    fn group_live(&self, group: i32) -> Result<bool> {
        if self.tree_only {
            return Fixed.group_live(group);
        }
        Err("fixture host cannot observe processes".into())
    }
    fn tree_busy(&self, _tree: &Path, _since: u64) -> Result<bool> {
        Err("fixture host cannot observe processes".into())
    }
}

#[test]
fn a_slot_not_proven_idle_stays_held_as_unknown_and_its_group_keeps_running() {
    for mode in [
        "unobservable",
        "unobservable-tree",
        "corrupt",
        "inconsistent",
        "impossible-group",
    ] {
        let dir = fixture();
        let result = helper(dir.path(), mode);
        assert!(
            result.status.success(),
            "{mode}: {}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[cfg(not(target_os = "linux"))]
#[test]
fn this_host_answers_every_process_observation_as_unknown() {
    for error in [
        Host.boot().unwrap_err(),
        Host.start().unwrap_err(),
        Host.group_live(1).unwrap_err(),
        Host.tree_busy(Path::new("/"), 0).unwrap_err(),
    ] {
        assert!(error.to_string().contains("unknown"), "{error}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_surviving_child_keeps_the_slot_until_it_exits_and_a_turns_own_edit_keeps_it_held() {
    exercise("start", "live-group");
}

fn helper(root: &Path, mode: &str) -> std::process::Output {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "workspace::worker::cron_recovery::tests::subprocess_helper",
            "--nocapture",
        ])
        .env("AC_CRON_RECOVERY_TEST", mode)
        .env("AC_CRON_TEST_ROOT", root)
        .env("AC_SLOTS", root.join("slots"))
        .env("AC_SLOT_COUNT", "1")
        .output()
        .unwrap()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    crate::test_child::repository(dir.path());
    dir
}

#[cfg(target_os = "linux")]
fn exercise(start_mode: &str, active_mode: &str) {
    let dir = fixture();
    let root = dir.path();
    let helper = |mode: &str| helper(root, mode);
    let start = helper(start_mode);
    assert!(
        start.status.success(),
        "{}",
        String::from_utf8_lossy(&start.stderr)
    );
    let busy = helper(active_mode);
    assert!(
        busy.status.success(),
        "{}",
        String::from_utf8_lossy(&busy.stderr)
    );
    std::thread::sleep(std::time::Duration::from_secs(4));
    let recovered = helper("recover");
    assert!(
        recovered.status.success(),
        "{}{}",
        String::from_utf8_lossy(&recovered.stdout),
        String::from_utf8_lossy(&recovered.stderr)
    );
    let dirty = helper("dirty");
    assert!(
        dirty.status.success(),
        "{}{}",
        String::from_utf8_lossy(&dirty.stdout),
        String::from_utf8_lossy(&dirty.stderr)
    );
    for mode in ["starting", "unmarked"] {
        let result = helper(mode);
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
fn a_slot_covers_what_its_turn_may_be_on_and_nothing_once_the_turn_is_gone() {
    let dir = fixture();
    let tree = dir.path().join("repo");
    let owner = "cron2-fixture:1:claude";
    let slot = json!({"tree": tree, "owner": owner, "token": "1.1"});
    let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
    let marker = |value: Value| {
        let mut value = value;
        value["owner"] = json!(owner);
        value["token"] = json!("1.1");
        write("cron-wake.json", &value.to_string());
    };
    let cover = || Cover::read(&slot);
    marker(json!({"handed":"handed","sortie":"s-handed","actor":"cron"}));
    let covered = cover();
    assert!(covered.covers(&stopped("handed", "s-handed")));
    assert!(!covered.covers(&stopped("other", "s-other")));
    let prefix = wake_files::prefix(owner);
    let mut observed = cover();
    observed.observe(&json!({"journal":{"tasks":[
        {"id":"taken","current_sortie":format!("ws-{prefix}take"),
         "sorties":[{"id":format!("ws-{prefix}take")}]},
        {"id":"older","current_sortie":"s-other",
         "sorties":[{"id":format!("ws-{prefix}old")}]}
    ]}}));
    assert!(observed.named.contains("taken"));
    assert!(!observed.named.contains("older"));
    let mut lost = observed;
    lost.observe(&json!({"journal":{"tasks":[
        {"id":"lost","current_sortie":"ws-unprefixed",
         "sorties":[{"id":"ws-unprefixed","owner":"cron"}]}
    ]}}));
    let mut recent = stopped("lost", "ws-unprefixed");
    recent.fresh = true;
    assert!(lost.covers(&recent), "a fresh unprefixed take is covered");
    recent.fresh = false;
    assert!(!lost.covers(&recent), "the fresh bound ends");
    marker(json!({"phase":"starting"}));
    let old = cover();
    assert!(
        old.covers(&stopped("new", "s-new")),
        "a marker with no journal pointer covers every task until its process ends"
    );
    fs::remove_file(wake_files::marker(&tree).unwrap()).unwrap();
    let unknown = cover();
    assert!(!unknown.tracked);
    assert!(unknown.covers(&stopped("handed", "s-handed")));
}

fn stopped(task: &str, sortie: &str) -> Stopped {
    Stopped {
        continues: None,
        task: task.to_owned(),
        sortie: sortie.to_owned(),
        handoff: format!("h-{task}"),
        fresh: false,
        unread: vec![],
    }
}
struct Stray {
    group: bool,
}

impl Observe for Stray {
    fn boot(&self) -> Result<String> {
        Fixed.boot()
    }
    fn start(&self) -> Result<u64> {
        Fixed.start()
    }
    fn group_live(&self, _group: i32) -> Result<bool> {
        Ok(self.group)
    }
    fn tree_busy(&self, _tree: &Path, _since: u64) -> Result<bool> {
        Ok(true)
    }
}

#[test]
fn a_process_left_behind_by_an_ended_turn_holds_the_slot_and_not_the_task() {
    let gone = |group, boot| busy(&Stray { group }, Path::new("/"), boot, 1, Some(7)).unwrap();
    assert_eq!(gone(true, "fixture-boot"), (true, false));
    assert_eq!(gone(false, "fixture-boot"), (true, true));
    assert_eq!(gone(true, "earlier-boot"), (true, true));
    let unrecorded = busy(
        &Stray { group: false },
        Path::new("/"),
        "fixture-boot",
        1,
        None,
    );
    assert_eq!(unrecorded.unwrap(), (true, false));
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
        let spawn = |group| {
            let mut sleep = Command::new("sleep");
            sleep.arg("60").process_group(group).spawn().unwrap()
        };
        let mut leader = spawn(0);
        let group = i32::try_from(leader.id()).unwrap();
        let mut left = spawn(group);
        let die = |child: &mut std::process::Child| {
            child.kill().unwrap();
            let unreaped = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
            waitid(WaitId::Pid(Pid::from_child(child)), unreaped).unwrap();
        };
        let live = || Host.group_live(group).unwrap();
        let running = live();
        die(&mut leader);
        let unreaped_leader = live();
        leader.wait().unwrap();
        let reaped_leader = live();
        die(&mut left);
        let only_unreaped = live();
        left.wait().unwrap();
        assert_eq!(
            [
                running,
                unreaped_leader,
                reaped_leader,
                only_unreaped,
                live()
            ],
            [true, true, true, false, false]
        );
    }
}
