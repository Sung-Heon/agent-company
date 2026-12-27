//! Peer CLI readiness, model routes and evidence of automatic starts.
use super::*;
use crate::seat_discovery::{enter, install};
use crate::seat_tick_test::discovery::entry::{self, Case};

fn peer_entry(case: Case) {
    let w = controller(&["fixture"], &[]);
    let peer = Peer::new(&w);
    peer.stand.set(vec![pane("%5", "shell", "", "running", json!({"pid":78,"started":7,"cwd":peer.slot().join("tree")}))]);
    case.select(&peer.stand);
    switch(&w, "on", true, &[], 0);
    let started = peer.step(&w)["reserve"].clone();
    assert_eq!(started["agent"], "opencode", "{started}");
    let name = started["name"].as_str().unwrap();
    if matches!(case, Case::Expire) {
        entry::swap_during_read(&peer.root, &peer.root.join("home"), &peer.stand, name);
    }
    let record: Value = serde_json::from_slice(&fs::read(peer.slot().join("tree/.worker/.ac/worker.json")).unwrap()).unwrap();
    case.before_entry(&peer.root, &peer.stand, &record);
    enter(&peer.root, &peer.root.join("home"), "opencode", name);
}

#[test]
fn an_unread_balance_at_the_start_keeps_a_peer_entry_free() { peer_entry(Case::Down); }
#[test]
fn a_changed_login_refuses_a_peer_entry_and_a_reading_that_expires_meanwhile_keeps_it_free() { peer_entry(Case::Expire); }

#[test]
fn the_survey_board_reservation_and_launch_read_the_allowance_of_the_listed_models() {
    let w = controller(&["fixture"], &[]);
    let peer = Peer::new(&w);
    install(&peer.root, &peer.stand, "agy");
    let at = now();
    let windows = |left: u64| json!([{"label":"5h","remaining":left,"resets_at":at / 1000 + 600},{"label":"7d","remaining":left,"resets_at":at / 1000 + 600}]);
    peer.stand.quotas(json!({"accounts":[{"id":"google:1a40d318853e04e906f7","provider":"google","gemini":true,
        "updated_at":at,"windows":windows(0),"other_windows":windows(70)}]}));
    peer.stand.set(vec![pane("%5", "shell", "", "running", json!({"pid":77,"started":5,"cwd":peer.slot().join("tree")}))]);
    let choose = |models: Value, expected: u64| {
        w.apply(&format!("models-{expected}"), "commander", json!({"operation":"seat_loop","enabled":true,"skip":[],"models":{"agy":models},"reason":"Fixture models","expected":expected}));
        let survey = success(peer.worker(&w).arg("survey").output().unwrap());
        fs::write(w.store.join("worker-peers.json"), json!({"fixture": survey}).to_string()).unwrap();
        (machine(&w, "agy")["availability"].clone(), peer.step(&w)["reserve"].clone())
    };
    let (board, refused) = choose(json!(["gemini-helium-high"]), 0);
    assert_eq!(board, "Quota exhausted");
    assert_eq!((&refused["reason"], &refused["fit"]), (&json!("ineligible"), &json!(false)), "{refused}");
    assert!(ledger(&w).is_empty());
    let (board, started) = choose(json!(["gemini-helium-high", "claude-sonnet-5-5-high"]), 1);
    assert_eq!(board, "Fit");
    assert_eq!((&started["act"], &started["agent"]), (&json!("started"), &json!("agy")), "{started}");
    let record: Value = serde_json::from_slice(&fs::read(peer.slot().join("tree/.worker/.ac/worker.json")).unwrap()).unwrap();
    assert_eq!(record["model"], "claude-sonnet-5-5-high");
}

pub(super) fn machine(w: &Workspace, agent: &str) -> Value {
    let view = w.show();
    let hosts = view["seat"]["machines"].as_array().unwrap();
    let peer = hosts.iter().find(|m| m["host"] == "fixture").unwrap();
    let agents = peer["agents"].as_array().unwrap();
    agents.iter().find(|a| a["name"] == agent).unwrap().clone()
}

pub(super) fn check_delivery(w: &Workspace, task: &str) {
    // A count of one could still be the idle alert. Only a receipt for this
    // exact report should clear main's last pending notice before release.
    let view = w.show_as(MAIN);
    let report = view["comments"].as_array().unwrap().iter().find(|c| c["id"] == "peer-report").unwrap();
    assert!(report["body"].as_str().unwrap().contains("report:ws-peer-report"));
    w.apply("read-report", MAIN, json!({"operation":"acknowledge","thread":task,"comment":report["id"],"digest":report["source"]["snapshot"]}));
    assert_eq!(crate::delivery::worker_helpers::main_pending(w, task), 0);

    let path = w.store.join("worker-peers.json");
    let mut survey = discover("fixture")["survey"].clone();
    // Changing readiness neither erases a delivery nor proves the timer still runs.
    for (positive, availability) in [(true, "Fit"), (false, "Quota exhausted")] {
        survey["agents"]["codex"]["quota"]["positive"] = json!(positive);
        fs::write(&path, json!({"fixture": survey}).to_string()).unwrap();
        let row = machine(w, "codex");
        assert_eq!(row["availability"], availability);
        assert_eq!(row["last"]["task"], task);
        assert_eq!(row["last"]["seat_start"], true);
    }
    fs::remove_file(path).unwrap();
}

#[path = "queue_pass_peer.rs"]
mod queue_pass_peer;
