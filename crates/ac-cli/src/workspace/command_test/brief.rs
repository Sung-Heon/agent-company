use super::Workspace;
use serde_json::json;

fn instruction(view: &serde_json::Value, id: &str) -> serde_json::Value {
    view["main_brief"]["instructions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .cloned()
        .unwrap()
}

fn listed(view: &serde_json::Value, list: &str, id: &str) -> bool {
    let rows = view["main_brief"][list].as_array().unwrap();
    rows.iter().any(|row| row["id"] == id)
}

#[test]
fn a_returning_main_sees_valid_superseded_and_uncertain_in_one_place() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.apply(
        "brief-open",
        "commander",
        json!({"operation":"open","title":"Brief work","body":"Check continuity","requirements":"Keep open work visible","session":"worker-a","consumer":"commander"}),
    );
    let open_id = w.show()["journal"]["tasks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.apply(
        "brief-b",
        "commander",
        json!({"operation":"comment","thread":thread,"body":"sonnet 금지, no Codex outside main"}),
    );
    let view = w.show();
    assert_eq!(view["main_brief"]["main_session"], "worker-a");
    assert_eq!(instruction(&view, "intent")["standing"], "uncertain");
    assert_eq!(instruction(&view, "brief-b")["standing"], "valid");
    w.apply(
        "brief-reply",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"noted"}),
    );
    w.apply(
        "brief-outcome",
        "worker-a",
        json!({"operation":"message_outcome","thread":thread,"source":"intent","kind":"declined","reference":"brief-reply","reason":"reversed by later instruction"}),
    );
    let latest = &officer(&w)["latest"];
    assert_eq!(latest["comment"], "brief-b");
    assert_eq!(
        latest["reply"],
        json!(null),
        "only the first request was declined"
    );
    assert_eq!(latest["settled"], false);
    w.apply(
        "brief-amend-b",
        "commander",
        json!({"operation":"amend","thread":thread,"comment":"brief-b","body":"sonnet 금지, no Codex outside main (final)"}),
    );
    w.apply(
        "brief-promise",
        "worker-a",
        json!({"operation":"promise","thread":thread,"body":"I will keep the constraint","source":"brief-b","deadline":"2030-01-01T00:00:00Z"}),
    );
    let view = w.show();
    assert_eq!(instruction(&view, "intent")["standing"], "superseded");
    assert_eq!(instruction(&view, "brief-b")["standing"], "valid");
    assert!(
        instruction(&view, "brief-b")["body"]
            .as_str()
            .unwrap()
            .contains("final")
    );
    assert_eq!(
        view["main_brief"]["superseded_texts"][0]["body"],
        "sonnet 금지, no Codex outside main"
    );
    assert!(listed(&view, "open_work", &open_id));
    assert_eq!(view["main_brief"]["open_work"][0]["title"], "Brief work");
    assert!(listed(&view, "open_promises", "brief-promise"));
    let promise = &view["main_brief"]["open_promises"][0];
    assert_eq!(promise["deadline"], "2030-01-01T00:00:00Z");
    assert_eq!(promise["body"], "I will keep the constraint");
    // Interrupt: another enrolled session takes the post.
    w.apply(
        "brief-bind-b",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show();
    assert_eq!(view["main_brief"]["main_session"], "worker-b");
    let latest = &view["main_brief"]["officer"]["latest"];
    assert_eq!(
        latest["reply"],
        json!(null),
        "a promise records no read digest"
    );
    assert_eq!(latest["settled"], false);
    assert_eq!(instruction(&view, "intent")["standing"], "superseded");
    assert_eq!(instruction(&view, "brief-b")["standing"], "valid");
    // The superseded instruction appears zero times among valid bodies, and
    // the latest constraint is the valid one.
    let valid: Vec<&str> = view["main_brief"]["instructions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["standing"] == "valid")
        .map(|i| i["body"].as_str().unwrap())
        .collect();
    assert_eq!(valid, vec!["sonnet 금지, no Codex outside main (final)"]);
    assert!(listed(&view, "open_work", &open_id));
    assert!(listed(&view, "open_promises", "brief-promise"));
    assert!(
        !view["main_brief"]["waiting_delivery"]
            .as_array()
            .unwrap()
            .is_empty(),
        "waiting delivery is in the same place"
    );
}

#[test]
fn a_successor_reads_the_outgoing_mains_handover_only_as_the_bound_main() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.apply(
        "handover-a",
        "worker-a",
        json!({"operation":"comment","thread":thread,"handover":true,"body":"Remaining work: start the MacBook timer."}),
    );
    assert!(
        w.show()["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty(),
        "the commander does not receive main's handover"
    );
    assert!(
        w.show_as("worker-b")["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty(),
        "another session does not receive the current main's handover"
    );
    w.apply(
        "amend-handover-a",
        "worker-a",
        json!({"operation":"amend","thread":thread,"comment":"handover-a","body":"Remaining work: start the MacBook timer, then read the board."}),
    );
    w.apply(
        "bind-b",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "handover-a");
    assert_eq!(handover[0]["thread"], thread);
    assert_eq!(handover[0]["origin"], "marked");
    assert_eq!(
        handover[0]["body"],
        "Remaining work: start the MacBook timer, then read the board."
    );
    let amended = view["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|comment| comment["id"] == "handover-a")
        .unwrap();
    assert_eq!(handover[0]["digest"], amended["amended"]["digest"]);
    assert!(
        w.show()["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        w.show_as("worker-a")["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    w.apply(
        "handover-b",
        "worker-b",
        json!({"operation":"comment","thread":thread,"handover":true,"body":"B's own handover."}),
    );
    let own = w.show_as("worker-b");
    assert_eq!(
        own["main_brief"]["handover"][0]["id"], "handover-a",
        "the live main does not receive its own handover"
    );
    w.apply(
        "bind-a-again",
        "worker-a",
        crate::conversation::binding(2, "worker-a"),
    );
    let next = w.show_as("worker-a");
    let handover = next["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1);
    assert_eq!(handover[0]["id"], "handover-b");
    assert_eq!(handover[0]["body"], "B's own handover.");
    w.apply(
        "revoke-for-vacancy",
        "commander",
        json!({"operation":"revoke_commission","commission":"commission","reason":"Fixture vacancy"}),
    );
    assert!(
        w.show_as("worker-a")["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty(),
        "a vacant seat exposes no handover"
    );
}

#[test]
fn an_unmarked_last_handover_surfaces_once_and_never_leaks_across_tenures() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.apply(
        "legacy-handover",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Legacy handover in an ordinary comment."}),
    );
    w.apply(
        "later-opinion",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"An opinion note, not a handover.","opinion_only":true}),
    );
    let image = crate::conversation::upload_image(&w)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.apply(
        "later-image-only",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"","images":[image]}),
    );
    let worker_task = w
        .apply(
            "worker-task",
            "commander",
            json!({"operation":"open","title":"Worker task","body":"Not a main-route handover.","requirements":"None.","session":"worker-b","consumer":"commander"}),
        )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let task_view = w.show();
    let worker_thread = task_view["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["target"]["kind"] == "task" && t["target"]["id"] == worker_task)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.apply(
        "later-worker-comment",
        "worker-a",
        json!({"operation":"comment","thread":worker_thread,"body":"Routine note on a worker thread."}),
    );
    w.apply(
        "bind-b",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-handover");
    assert_eq!(handover[0]["origin"], "last");
    assert_eq!(
        handover[0]["body"],
        "Legacy handover in an ordinary comment."
    );
    w.apply(
        "bind-a-after-silent-b",
        "worker-a",
        crate::conversation::binding(2, "worker-a"),
    );
    assert!(
        w.show_as("worker-a")["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty(),
        "an earlier tenure's note does not return when the next tenure left none"
    );
}

#[test]
fn relief_with_a_revocation_and_new_commission_still_carries_the_previous_handover() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.apply(
        "handover-before-relief",
        "worker-a",
        json!({"operation":"comment","thread":thread,"handover":true,"body":"Remaining: review the waits."}),
    );
    w.apply(
        "relief-revoke",
        "commander",
        json!({"operation":"revoke_commission","commission":"commission","reason":"Relieve worker-a"}),
    );
    let source = w.show()["comments"][0]["source"].clone();
    w.apply(
        "relief-commission",
        "commander",
        json!({"operation":"commission","role":"main","sessions":["worker-a","worker-b"],"scope":{"kind":"company"},"capabilities":["create","work","manage","assess","publish"],"source":source,"reason":"Relief commission"}),
    );
    w.apply(
        "relief-bind",
        "worker-b",
        json!({"operation":"bind","commission":"relief-commission","generation":0,"session":"worker-b","reason":"Relieve worker-a","evidence":[{"reference":"fixture","observation":"worker-b is enrolled"}]}),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "handover-before-relief");
    w.apply(
        "relief-task",
        "commander",
        json!({"operation":"open","title":"Read the handover","body":"Use the board.","requirements":"Keep the handover visible.","session":null,"consumer":"commander"}),
    );
    let task = w.show()["journal"]["tasks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let route = format!("state?task={task}");
    let main_task = w.read("worker-b", &route, &[]);
    assert_eq!(
        main_task["main_brief"]["handover"][0]["id"],
        "handover-before-relief"
    );
    let other_task = w.read("worker-a", &route, &[]);
    assert!(
        other_task["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let look = w.show_in_view("worker-b", "look");
    assert!(
        look["main_brief"].get("handover").is_none(),
        "the look projection does not carry handover bodies"
    );
}

#[test]
fn a_marked_handover_survives_its_thread_being_rerouted_before_relief() {
    let w = Workspace::new();
    let _main_thread = crate::conversation::start(&w);
    w.apply(
        "handover-task-open",
        "commander",
        json!({"operation":"open","title":"Task left for next main","body":"Left work.","requirements":"Keep it visible.","session":null,"consumer":"commander"}),
    );
    let view = w.show();
    let task = view["journal"]["tasks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = view["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["target"]["kind"] == "task" && t["target"]["id"] == task)
        .unwrap()
        .clone();
    let thread_id = thread["id"].as_str().unwrap().to_owned();
    w.apply(
        "handover-on-task",
        "worker-a",
        json!({"operation":"comment","thread":thread_id,"handover":true,"body":"Continue this task."}),
    );
    w.apply(
        "reroute-handover-thread",
        "commander",
        json!({"operation":"assign","thread":thread_id,"generation":thread["generation"],"expected":thread["basis"]["task"]["expected"],"session":"worker-b","reason":"Worker takes the thread"}),
    );
    w.apply(
        "bind-b-after-reroute",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "handover-on-task");
    assert_eq!(handover[0]["thread"], thread_id);
}

#[test]
fn ordinary_fallback_accepts_explicit_false_flags_and_skips_true_flags() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.apply(
        "false-flags-handover",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Handover with explicit false flags.","opinion_only":false,"request_reply":false}),
    );
    w.apply(
        "bind-after-false-flags",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "false-flags-handover");
    assert_eq!(handover[0]["origin"], "last");

    let w2 = Workspace::new();
    let thread2 = crate::conversation::start(&w2);
    w2.apply(
        "true-flag-ordinary",
        "worker-a",
        json!({"operation":"comment","thread":thread2,"body":"Opinion only true.","opinion_only":true}),
    );
    w2.apply(
        "bind-after-true-flag",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    assert!(
        w2.show_as("worker-b")["main_brief"]["handover"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn only_the_current_main_on_a_main_route_can_mark_a_handover() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.reject(
        "not-main-handover",
        "worker-b",
        json!({"operation":"comment","thread":thread,"handover":true,"body":"Not main"}),
    );
    let image = crate::conversation::upload_image(&w)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.reject(
        "image-only-handover",
        "worker-a",
        json!({"operation":"comment","thread":thread,"handover":true,"body":"","images":[image]}),
    );
    for (key, extra) in [
        ("conflicting-handover", json!({"landing_review":true})),
        ("false-review-handover", json!({"landing_review":false})),
        ("opinion-handover", json!({"opinion_only":true})),
        ("false-opinion-handover", json!({"opinion_only":false})),
        ("reply-handover", json!({"in_reply_to":"intent"})),
        (
            "answer-handover",
            json!({"in_reply_to":"intent","outcome":"answered"}),
        ),
        ("reason-handover", json!({"reason":"Not standalone"})),
        ("request-reply-handover", json!({"request_reply":true})),
        (
            "false-request-reply-handover",
            json!({"request_reply":false}),
        ),
        (
            "digest-handover",
            json!({"in_reply_to":"intent","reply_digest":"digest"}),
        ),
        ("report-handover", json!({"report":"missing-report"})),
    ] {
        let mut command =
            json!({"operation":"comment","thread":thread,"handover":true,"body":"Not standalone"});
        for (field, value) in extra.as_object().unwrap() {
            command[field] = value.clone();
        }
        w.reject(key, "worker-a", command);
    }
    w.apply(
        "bad-task",
        "commander",
        json!({"operation":"open","title":"Not a main route","body":"Body","requirements":"Requirements","session":"worker-b","consumer":"commander"}),
    );
    let view = w.show();
    let task = view["journal"]["tasks"][0]["id"].as_str().unwrap();
    let task_thread = view["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["target"]["kind"] == "task" && t["target"]["id"] == task)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.reject(
        "off-route-handover",
        "worker-a",
        json!({"operation":"comment","thread":task_thread,"handover":true,"body":"Not a main route"}),
    );
}

fn officer(w: &Workspace) -> serde_json::Value {
    w.show()["main_brief"]["officer"].clone()
}

#[path = "officer.rs"]
mod officer_tests;
