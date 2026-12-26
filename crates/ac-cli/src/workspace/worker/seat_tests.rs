use super::*;
use serde_json::json;

#[test]
fn candidate_needs_ready_untaken_unheld_unanswered_and_open_goal_routing_is_free() {
    let mut tasks = Vec::new();
    let mut threads = Vec::new();
    let mut work = Vec::new();
    for (id, session) in [
        ("wb-ready", None),
        ("wb-taken", None),
        ("wb-held", None),
        ("wb-asked", None),
        ("wb-affected", None),
        ("wb-undecided", None),
        ("wb-routed", Some("someone")),
        ("wb-main", Some("main-1")),
        (
            "ws-state-build-0123456789abcdef0123456789abcdef01234567",
            None,
        ),
        ("wb-ended", Some("ghost-1")),
    ] {
        tasks.push(
            json!({"id":id,"state":{"phase":"ready","generation":1},"mission":"m1",
            "current_sortie":(id == "wb-taken").then_some("s1"), "latest_report":null}),
        );
        threads.push(
            json!({"id":format!("th-{id}"),"target":{"kind":"task","id":id},
            "session":session,"hold_seconds":if id=="wb-held" {30} else {0}}),
        );
        work.push(json!({"task":id,"undecided":id=="wb-undecided"}));
    }
    let mut view = json!({
        "journal":{"tasks":tasks}, "threads":threads, "goals":[{"mission":"m1","work":work}],
        "sessions":[{"id":"someone"},{"id":"main-1"}], "order":["wb-main","wb-ready","wb-ended"],
        "questions":[{"current":true,"answer":null,"thread":"th-wb-asked",
                      "affects":[{"kind":"task","id":"wb-affected"}]}],
    });
    assert_eq!(
        candidates(&view, "main-1"),
        vec![
            "wb-main",
            "wb-ready",
            "wb-ended",
            "ws-state-build-0123456789abcdef0123456789abcdef01234567"
        ]
    );
    assert!(!available(&view, "main-1", || Ok(2)).unwrap().1);
    assert!(available(&view, "main-1", || Ok(3)).unwrap().1);
    view["journal"]["tasks"][0]["repository"] = json!("other");
    assert_eq!(
        available(&view, "main-1", || Ok(3)).unwrap(),
        (vec!["wb-ready".into()], false)
    );
}
