use super::*;

const MAC: &str = "mac";
const DRAFTS: [(&str, &str); 2] = [(TASK, "a"), (SECOND, "b")];

fn offer(w: &Workspace, task: &str) -> Value {
    let list = answer(w, MAC, discover(MAC));
    list["offers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["task"] == task)
        .unwrap_or_else(|| panic!("Missing {task}: {list}"))
        .clone()
}

fn reserve(w: &Workspace, task: &str) -> String {
    let won = answer(w, MAC, nominate(discover(MAC), &offer(w, task)));
    assert_eq!(won["act"], "reserved", "{won}");
    assert_eq!(won["task"], task);
    if let Some(tail) = won["tail"].as_str() {
        for (_, letter) in DRAFTS {
            assert!(!tail.contains(&letter.repeat(40)));
        }
    }
    won["name"].as_str().unwrap().into()
}

fn registration(w: &Workspace, name: &str) -> Value {
    let request = json!({"op":"register","name":name,"agent":"codex","provider_session":format!("native-{name}")});
    answer(w, MAC, request)
}

fn register(w: &Workspace, task: &str) -> String {
    let name = reserve(w, task);
    let reply = registration(w, &name);
    assert_eq!(reply["act"], "registered", "{reply}");
    assert_eq!(reply["task"], task);
    assert_eq!(
        reply["key"],
        fs::read_to_string(w.credential(&name)).unwrap()
    );
    name
}

fn finish(w: &Workspace, name: &str) {
    let done = answer(w, MAC, json!({"op":"finish","name":name,"gone":true}));
    assert_eq!(done["act"], "finished");
}

fn take(w: &Workspace, task: &str) -> Value {
    json!({"operation":"take","task":task,"expected":w.basis_for(task)})
}

fn hold(seconds: u64) -> Value {
    json!({"operation":"hold","thread":TASK,"seconds":seconds,"reason":"Check the gate"})
}

fn released() -> Workspace {
    let w = controller(&[MAC, "other"], &["second", "third"]);
    switch(&w, "on", true, &[], 0);
    w.apply("gate", MAIN, take(&w, THIRD));
    finish(&w, &reserve(&w, TASK));
    for (task, letter) in DRAFTS {
        let owner = register(&w, task);
        let claim = w.apply(&format!("start-{letter}"), &owner, take(&w, task));
        w.apply(&format!("wait-{letter}"), &owner, json!({
            "operation":"wait","task":task,"expected":w.basis_for(task),"sortie":claim["result"]["key"],
            "reason":"Needs the Mac check","resume_when":"Check accepted","after":[THIRD],
            "uncertain":false,"commit":letter.repeat(40)
        }));
        finish(&w, &owner);
    }
    retire::report(&w, MAIN, THIRD);
    let waiting = answer(&w, MAC, discover(MAC));
    assert_eq!(waiting["reason"], "held", "{waiting}");
    w.apply("accepted", "commander", json!({
        "operation":"assess","task":THIRD,"expected":w.basis_for(THIRD),"report":format!("ws-{MAIN}-report"),
        "verdict":"accept","summary":"Verified on the Mac.",
        "evidence":[{"reference":"test","observation":"Counterexample: The Mac cannot run the check.\nRuled out by running it."}]
    }));
    w
}

#[test]
fn released_waits_deliver_each_saved_commit_once_and_only_new_reports_renew_attempts() {
    let w = released();
    for (task, letter) in DRAFTS {
        let expected = take(&w, task);
        if task == SECOND {
            finish(&w, &reserve(&w, task));
        }
        let owner = register(&w, task);
        let facts = observed(&w, &owner, task);
        assert_eq!(facts["routed"], true);
        assert_eq!(facts["phase"], "waiting");
        assert_eq!(facts["taken"], false);
        if task == TASK {
            w.reject("wrong-task", &owner, take(&w, SECOND));
        }
        w.reject(&format!("competing-{letter}"), MAIN, expected.clone());
        let key = format!("resume-{letter}");
        let receipt = w.apply(&key, &owner, expected.clone());
        let saved = format!("Continue from {}:", letter.repeat(40));
        let continuation = receipt["result"]["continues"].as_str().unwrap();
        assert!(continuation.starts_with(&saved), "{continuation}");
        assert_eq!(w.apply(&key, &owner, expected.clone()), receipt);
        w.reject(&format!("late-{letter}"), MAIN, expected);
        assert_eq!(observed(&w, &owner, task)["taken"], true);
        retire::report(&w, &owner, task);
        finish(&w, &owner);
        if task == SECOND {
            w.apply("repair", "commander", json!({
                "operation":"assess","task":task,"expected":w.basis_for(task),"report":format!("ws-{owner}-report"),
                "verdict":"reject","summary":"Repair the handoff.",
                "evidence":[{"reference":"test","observation":"One check still fails."}]
            }));
        }
    }
    for _ in 0..2 {
        finish(&w, &reserve(&w, SECOND));
    }
    let stopped = answer(&w, MAC, discover(MAC));
    assert_eq!(stopped["reason"], "exhausted", "{stopped}");
}

pub(super) fn repair(w: &Workspace, owner: &str) -> String {
    use sha2::{Digest, Sha256};
    w.apply("first", owner, take(w, TASK));
    let saved = "c".repeat(40);
    w.apply("delivery", owner, json!({
        "operation":"report","task":TASK,"expected":w.basis_for(TASK),"sortie":"ws-first",
        "summary":"Delivered","commit":saved,"evidence":[{"reference":"test","observation":"Initial check passed"}]
    }));
    if owner != MAIN {
        finish(w, owner);
    }
    let digest = Sha256::digest(format!("{TASK}:ws-delivery"));
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    let trigger = format!("repair-{hex}");
    w.apply(
        &trigger,
        MAIN,
        json!({"operation":"comment","thread":TASK,"body":"Check the other configuration."}),
    );
    w.apply(
        "restart",
        MAIN,
        json!({
            "operation":"assign","thread":TASK,"generation":thread(&w.show(),TASK)["generation"],
            "expected":w.basis_for(TASK),"session":null,"resume_report":"ws-delivery",
            "resume_trigger":trigger,"reason":"Repair the delivery"
        }),
    );
    saved
}

#[test]
fn a_repair_after_a_new_report_reopens_exhausted_ready_work() {
    let w = controller(&[MAC], &[]);
    switch(&w, "on", true, &[], 0);
    finish(&w, &reserve(&w, TASK));
    let owner = register(&w, TASK);
    let saved = repair(&w, &owner);
    let next = register(&w, TASK);
    let claim = take(&w, TASK);
    w.apply("pause-repair", MAIN, hold(600));
    w.reject("held-repair", &next, claim.clone());
    w.apply("release-repair", MAIN, hold(0));
    w.apply("revise-repair", "commander", json!({
        "operation":"revise","task":TASK,"expected":w.basis_for(TASK),"title":"Updated work",
        "requirements":"Changed repair requirements.","consumer":"commander","reason":"Changed target"
    }));
    w.reject("stale-repair", &next, take(&w, TASK));
    finish(&w, &next);
    let current = register(&w, TASK);
    let result = w.apply("repair-take", &current, take(&w, TASK));
    let continuation = result["result"]["continues"].as_str().unwrap();
    assert!(continuation.contains(&saved), "{continuation}");
}

#[test]
fn a_hold_a_competing_take_and_a_revised_prerequisite_fence_peer_resumption() {
    let w = released();
    let stale =
        |row: &Value| answer(&w, "other", nominate(discover("other"), row))["reason"].clone();
    let other = offer(&w, SECOND);
    w.apply("taken", MAIN, take(&w, SECOND));
    assert_eq!(stale(&other), "stale");
    let held = offer(&w, TASK);
    w.apply("pause", MAIN, hold(600));
    let board = w.show();
    let turn = board["goals"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["pulse"]["turns"].as_array().unwrap())
        .find(|t| t["task"] == TASK)
        .unwrap();
    assert_ne!(turn["pickup"], true, "{turn}");
    let blocked = &board["home"]["blocked"];
    assert!(
        blocked
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["task"] == TASK && r["state"] == "on_hold"),
        "{blocked}"
    );
    let paused = answer(&w, MAC, discover(MAC));
    assert_eq!(paused["reason"], "held", "{paused}");
    assert_eq!(paused["held"][0]["task"], TASK, "{paused}");
    assert_eq!(stale(&held), "stale");
    w.apply("release", MAIN, hold(0));
    w.apply(
        "decide",
        MAIN,
        json!({"operation":"question","thread":TASK,
        "basis":thread(&w.show(),TASK)["basis"],"body":"Continue the repair?",
        "options":["Continue","Stop"],"respondent":"commander","affects":[],"supersedes":null}),
    );
    let asked = answer(&w, MAC, discover(MAC));
    assert_eq!(asked["reason"], "held", "{asked}");
    assert_eq!(asked["held"][0]["reason"], "question", "{asked}");
    w.apply(
        "decided",
        "commander",
        json!({"operation":"answer","thread":TASK,
        "question":"decide","basis":thread(&w.show(),TASK)["basis"],"body":"Continue"}),
    );
    let pending = reserve(&w, TASK);
    switch(&w, "disable", false, &[], 1);
    assert_ne!(answer(&w, MAC, discover(MAC))["act"], "reserved");
    switch(&w, "enable", true, &[], 2);
    let replay = answer(&w, MAC, discover(MAC));
    assert_eq!(replay["act"], "reserved", "{replay}");
    assert_eq!(replay["name"], pending);
    w.apply("pre-register", MAIN, hold(600));
    assert_ne!(answer(&w, MAC, discover(MAC))["act"], "reserved");
    assert_eq!(registration(&w, &pending)["act"], "refused");
    assert!(!w.credential(&pending).exists());
    finish(&w, &pending);
    w.apply("post-register", MAIN, hold(0));
    let owner = register(&w, TASK);
    let claim = take(&w, TASK);
    w.apply("late-hold", MAIN, hold(600));
    w.reject("held-at-take", &owner, claim.clone());
    w.apply("unhold", MAIN, hold(0));
    w.apply("new-gate", "commander", json!({
        "operation":"revise","task":THIRD,"expected":w.basis_for(THIRD),"title":"Mac check",
        "requirements":"Test another configuration.","consumer":"commander","reason":"Changed target"
    }));
    w.reject("changed-gate", &owner, claim);
    assert_eq!(observed(&w, &owner, TASK)["phase"], "waiting");
    finish(&w, &owner);
    let list = answer(&w, MAC, discover(MAC));
    assert!(
        list["offers"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|o| o["task"] == THIRD),
        "{list}"
    );
}
