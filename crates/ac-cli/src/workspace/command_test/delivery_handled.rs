use super::*;

fn waiting(w: &Workspace) -> Vec<String> {
    let pending = w.show()["delivery"]["pending"].clone();
    let rows = pending.as_array().unwrap().iter().filter(|row| row["session"] == "worker-c");
    rows.flat_map(|row| row["messages"].as_array().unwrap().clone())
        .map(|message| message["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_report_is_typed_only_while_its_task_waits_on_it() {
    let (mut w, stand, thread, sortie) = taken_by_b();
    stand.set(vec![]);
    let file = |key: &str, sortie: &Value| {
        let mut record = json!({"operation":"report","task":thread,"expected":w.basis_for(&thread),"sortie":sortie,"summary":"Ready to judge.","evidence":[{"reference":"fixture","observation":"Checked."}]});
        if key == "wait-b" {
            record = json!({"operation":"wait","task":thread,"expected":w.basis_for(&thread),"sortie":sortie,"reason":"Which base?","resume_when":"Main answers","uncertain":true});
        }
        w.apply(key, "worker-b", record);
        assert_eq!(waiting(&w), [key], "only the newest one waits");
    };
    let phase = || w.show()["journal"]["tasks"][0]["state"]["phase"].clone();
    file("report-b", &sortie);
    let review = |key: &str, report: Value| {
        w.apply(key,"worker-c",json!({"operation":"comment","thread":thread,"landing_review":true,"report":report,"body":"Reviewed."}));
    };
    w.apply("said","worker-c",json!({"operation":"comment","thread":thread,"body":"An unrelated remark."}));
    review("automatic", Value::Null);
    assert_eq!(waiting(&w), ["report-b"], "neither a remark nor an automatic review decides");
    review("main", json!("ws-report-b"));
    assert_eq!(waiting(&w), [""; 0], "main reviewed this report");
    assert_eq!(phase(), "reported");
    file("wait-b", &sortie);
    for (id, body) in [("said", "An unrelated remark."), ("automatic", "Reviewed."), ("main", "Reviewed.")] {
        w.read_message("worker-b", id, body);
    }
    file("report-c", &sortie);

    let view = w.show();
    w.apply("goal","commander",json!({"operation":"interpret","thread":thread,"basis":view["threads"][0]["basis"],"mission":view["journal"]["tasks"][0]["mission"],"mission_revision":1,"title":"Deliver","intent":"A changed intent.","source":view["comments"][0]["source"],"reason":"The goal changed."}));
    assert_eq!(phase(), "ready");
    assert_eq!(waiting(&w), ["report-c"], "a goal edit judges no report");
    w.apply("revise","commander",json!({"operation":"revise","task":thread,"expected":w.basis_for(&thread),"title":"Deliver","requirements":"Repair it.","consumer":"commander","reason":"Repair"}));
    assert_eq!(waiting(&w), [""; 0]);

    let again = w.apply("again","worker-b",json!({"operation":"take","task":thread,"expected":w.basis_for(&thread)}));
    file("report-d", &again["result"]["key"]);
    stand.rounds();
    w.apply("accept","commander",json!({"operation":"assess","task":thread,"expected":w.basis_for(&thread),"report":"ws-report-d","verdict":"accept","summary":"Judged.","evidence":[{"reference":"fixture","observation":"Counterexample: Lost input.\nRuled out by checking input."}]}));
    assert_eq!(waiting(&w), [""; 0]);
    say(&w, "worker-c", &thread, "kept-for-the-absent-worker");
    stand.set(vec![pane("%1", "codex", "fixture-c", "idle", json!({}))]);
    let observed = until("ended session records its missed message", || {
        let receivers = w.show()["delivery"]["receivers"].clone();
        receivers.as_array()?.iter().find(|r| {
            r["session"] == "worker-b"
                && r["receiver"] == "unmatched"
                && r["missed"].as_array().is_some_and(|m| m.iter().any(|x| x["id"] == "kept-for-the-absent-worker"))
        }).map(|r| r["observed_at"].clone())
    });
    assert_eq!(stand.posts(200).len(), 1, "only the worker's opening was typed");
    w.stop();
    w.start();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let seen = stand.0.lock().unwrap().observations;
    std::thread::sleep(std::time::Duration::from_secs(3));
    let after = w.show();
    assert_eq!(stand.0.lock().unwrap().observations, seen, "ended session is not probed again after restart");
    assert!(after["delivery"]["receivers"].as_array().unwrap().iter().any(|r| r["session"] == "worker-b" && r["receiver"] == "unmatched" && r["observed_at"] == observed && r["missed"].as_array().unwrap().iter().any(|m| m["id"] == "kept-for-the-absent-worker")), "ended session records its missed messages once across restart");
    assert_eq!(after["comments"].as_array().unwrap().iter().filter(|c| c["id"] == "report-d" || c["id"] == "kept-for-the-absent-worker").map(|c| c["acknowledged_by"].clone()).collect::<Vec<_>>(), vec![json!([]), json!([])], "no reader is written for the ended receiver");
    w.apply("amend-d","worker-b",json!({"operation":"amend","thread":thread,"comment":"report-d","body":"Corrected."}));
    let typed = receive(&w, &stand, 1, "fixture-c");
    assert!(typed["text"].as_str().unwrap().contains("> Corrected."));
}
