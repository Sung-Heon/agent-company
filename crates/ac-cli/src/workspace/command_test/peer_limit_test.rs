use super::*;
use crate::delivery::worker_helpers::peer_entry;

fn go_left(peer: &Peer, remaining: u64) {
    peer.stand.quotas(json!({"accounts":[{
        "id":"go:1a40d318853e04e906f7","provider":"go","updated_at":now(),
        "windows":[{"label":"5h","remaining":remaining},{"label":"7d","remaining":90},{"label":"month","remaining":90}]
    }]}));
}

fn start_opencode(w: &Workspace, peer: &Peer) -> String {
    let tree = peer.slot().join("tree");
    let shell = json!({"pid":78,"started":7,"cwd":tree});
    peer.stand.set(vec![pane("%5", "shell", "", "running", shell)]);
    switch(w, "on", true, &["codex"], 0);
    let started = peer.step(w)["reserve"].clone();
    assert_eq!((started["act"].clone(), started["agent"].clone()), (json!("started"), json!("opencode")), "{started}");
    assert_eq!(started["task"], TASK);
    let name = started["name"].as_str().unwrap().to_owned();
    let files = tree.join(".worker/.ac");
    let record_path = files.join("worker.json");
    let read = |path: &Path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let mut record = read(&record_path);
    assert_eq!(record["go_fallback"], json!(true));
    record["entry_go_fallback"] = json!(true);
    fs::write(&record_path, record.to_string()).unwrap();
    fs::write(files.join("agent"), "124").unwrap();
    limited(peer, 0);
    assert_eq!(peer.follow(w)["act"], "register");
    name
}

fn limited(peer: &Peer, after_seq: u64) {
    let now = now();
    let terminal = json!({"kind":"free_limit","after_seq":after_seq,"failed_at":now,"retry_after_ms":1000});
    let facts = json!({"pid":124,"started":8,"cwd":peer.slot().join("tree"),"task":{"finished_at":now,"terminal":terminal}});
    peer.stand.set(vec![pane("%5", "opencode", "native-peer", "idle", facts)]);
}

#[test]
fn open_code_can_recover_before_taking_only_its_still_released_wait() {
    let w = controller(&["fixture"], &["second"]);
    let take = |task: &str| json!({"operation":"take","task":task,"expected":w.basis_for(task)});
    let started = w.apply("draft", MAIN, take(TASK));
    w.apply("wait", MAIN, json!({"operation":"wait","task":TASK,"expected":w.basis_for(TASK),
        "sortie":started["result"]["key"],"reason":"Needs check","resume_when":"Check accepted",
        "after":[SECOND],"uncertain":false}));
    w.apply("check", MAIN, take(SECOND));
    retire::report(&w, MAIN, SECOND);
    w.apply("accept", "commander", json!({"operation":"assess","task":SECOND,
        "expected":w.basis_for(SECOND),"report":format!("ws-{MAIN}-report"),"verdict":"accept",
        "summary":"Passed","evidence":[{"reference":"fixture",
        "observation":"Counterexample: The check failed.\nRuled out by running it."}]}));
    check_recovery(&w, SECOND);
}

#[test]
fn a_paid_repair_continues_only_while_its_assignment_is_current() {
    let w = controller(&["fixture"], &[]);
    resume::repair(&w, MAIN);
    check_recovery(&w, TASK);
}

fn check_recovery(w: &Workspace, changed: &str) {
    let peer = Peer::new(w);
    let name = start_opencode(w, &peer);
    let tick = || {
        let tick: Value = serde_json::from_slice(&peer.tick(w).stdout).unwrap();
        let entry = peer_entry(&tick, &name);
        assert_eq!(entry["act"], "look", "{entry}");
        assert_eq!(entry["taken"], false, "{entry}");
        entry["says"].as_str().unwrap().to_owned()
    };
    let hold = |seconds| json!({"operation":"hold","thread":TASK,"seconds":seconds,"reason":"Check the pickup"});
    let switched = || peer.stand.posts(200).iter().filter(|p| p["delivery"] == true && p["model"].is_object()).count();
    go_left(&peer, 70);
    w.apply("hold", MAIN, hold(600));
    let blocked = tick();
    assert!(blocked.contains("no longer eligible"), "{blocked}");
    assert_eq!(switched(), 0);
    w.apply("release", MAIN, hold(0));
    let recovered = tick();
    assert!(recovered.contains("switched to opencode-go/custom"), "{recovered}");
    tick();
    assert_eq!(switched(), 1);
    w.apply("revise", "commander", json!({"operation":"revise","task":changed,
        "expected":w.basis_for(changed),"title":"Check","requirements":"Check again.",
        "consumer":"commander","reason":"Changed the target"}));
    limited(&peer, 1);
    let stale = tick();
    assert!(stale.contains("no longer eligible"), "{stale}");
    assert_eq!(switched(), 1);
    assert!(!peer.stand.posts(200).iter().any(|p| p["text"] == "exit"));
}

#[test]
fn a_peer_shows_a_blocked_free_limit_switches_once_per_episode_and_clears_its_board_reading() {
    let w = controller(&["fixture"], &[]);
    let peer = Peer::new(&w);
    let name = start_opencode(&w, &peer);
    let files = peer.slot().join("tree/.worker/.ac");
    let tick = || {
        let tick: Value = serde_json::from_slice(&peer.tick(&w).stdout).unwrap();
        peer_entry(&tick, &name)
    };
    let says = |entry: &Value, part: &str| assert!(entry["says"].as_str().unwrap().contains(part), "{part}: {entry}");
    let switches = || -> Vec<Value> {
        let posts = peer.stand.posts(200).into_iter();
        posts.filter(|post| post["delivery"] == true && post["model"].is_object()).collect()
    };
    let subject = format!("Worker {name} free limit");
    let shown = || w.show()["conditions"].as_array().unwrap().iter().find(|row| row["subject"] == subject).cloned();
    let saved = || -> Value { serde_json::from_slice(&fs::read(files.join("free-limit.json")).unwrap()).unwrap() };

    go_left(&peer, 0);
    let blocked = tick();
    assert_eq!((&blocked["standing"], &blocked["act"]), (&json!("finished"), &json!("look")), "{blocked}");
    says(&blocked, "Go balance is exhausted");
    says(&blocked, "no exit was typed");
    assert!(switches().is_empty());
    let row = shown().expect("the peer worker board reason");
    assert_eq!(row["level"], "attention");
    let summary = row["summary"].as_str().unwrap();
    assert!(summary.contains("Go balance is exhausted") && summary.contains("claim:"), "{summary}");
    let look = Command::new(env!("CARGO_BIN_EXE_ac"))
        .args(["workspace", "look", &w.endpoint])
        .arg(w.credential("commander"))
        .env("AC_SLOTS", peer.root.join("slots"))
        .output()
        .unwrap();
    assert!(look.status.success());
    let look = String::from_utf8_lossy(&look.stdout);
    assert!(look.contains(&format!("condition {subject} attention")), "{look}");
    assert_eq!((&saved()["state"], &saved()["condition"]), (&json!("blocked"), &json!(true)));

    go_left(&peer, 70);
    for (episode, standing) in ["finished", "stalled"].into_iter().enumerate() {
        if episode == 1 {
            w.apply("take", &name, json!({"operation":"take","task":TASK,"expected":w.basis_for(TASK)}));
            limited(&peer, 0);
        }
        let switched = tick();
        assert_eq!((&switched["standing"], &switched["act"]), (&json!(standing), &json!("look")), "{switched}");
        says(&switched, "switched to opencode-go/custom");
        let posts = switches();
        assert_eq!(posts.len(), episode + 1, "{posts:?}");
        let post = &posts[episode];
        assert_eq!(post["model"], json!({"providerID":"opencode-go","id":"custom"}));
        assert_eq!(post["text"], "Continue from where you left off.");
        assert!(post["id"].as_str().unwrap().starts_with("worker-limit-"));
        assert_eq!((&saved()["episode"], &saved()["state"]), (&post["id"], &json!("done")));
        assert!(shown().is_none());
        tick();
        assert_eq!(switches().len(), episode + 1, "the peer retries no completed episode");
    }
    assert!(!peer.stand.posts(200).iter().any(|post| post["text"] == "exit"));

    go_left(&peer, 0);
    limited(&peer, 1);
    tick();
    assert!(shown().is_some());
    fs::remove_file(files.join("free-limit.json")).unwrap();
    fs::write(peer.store.join("network-hold"), "").unwrap();
    fs::write(files.join("exit"), "").unwrap();
    peer.stand.set(vec![]);
    let released = peer.follow(&w);
    assert_eq!(released["act"], "release", "{released}");
    assert!(shown().is_none(), "release clears the board without the local record");
    assert!(!w.credential(&name).exists());
}
