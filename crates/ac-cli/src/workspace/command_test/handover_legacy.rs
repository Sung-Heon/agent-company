use super::{Workspace, forget_recorded_route, task_thread};
use serde_json::json;

#[test]
fn a_take_of_a_waiting_main_task_changes_the_legacy_route() {
    let w = Workspace::new();
    let main_thread = crate::conversation::start(&w);
    w.apply(
        "legacy-before-waiting-take",
        "worker-a",
        json!({"operation":"comment","thread":main_thread,"body":"Legacy handover before waiting take."}),
    );
    forget_recorded_route(&w, "legacy-before-waiting-take");
    let prerequisite = w.apply(
        "prerequisite-task",
        "commander",
        json!({"operation":"open","title":"Prerequisite task","body":"Work.","requirements":"None.","session":null,"consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let prereq_take = w.apply(
        "take-prerequisite",
        "worker-a",
        json!({"operation":"take","task":prerequisite,"expected":w.basis_for(&prerequisite)}),
    );
    let prereq_sortie = prereq_take["result"]["key"].as_str().unwrap().to_owned();
    w.apply(
        "report-prerequisite",
        "worker-a",
        json!({"operation":"report","task":prerequisite,"expected":w.basis_for(&prerequisite),"sortie":prereq_sortie,"summary":"Prerequisite done.","evidence":[{"reference":"fixture","observation":"Prerequisite work observed."}]}),
    );
    w.apply(
        "accept-prerequisite",
        "commander",
        json!({"operation":"assess","task":prerequisite,"expected":w.basis_for(&prerequisite),"report":"ws-report-prerequisite","verdict":"accept","summary":"Accepted.","evidence":[{"reference":"fixture","observation":"Counterexample: Prerequisite remains unaccepted.\nRuled out by the accepted prerequisite report."}]}),
    );
    let task = w.apply(
        "waiting-main-task",
        "commander",
        json!({"operation":"open","title":"Waiting main task","body":"Work.","requirements":"None.","session":null,"consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    let taken = w.apply(
        "take-ready-main",
        "worker-a",
        json!({"operation":"take","task":task,"expected":w.basis_for(&task)}),
    );
    let sortie = taken["result"]["key"].as_str().unwrap().to_owned();
    w.apply(
        "wait-main",
        "worker-a",
        json!({"operation":"wait","task":task,"expected":w.basis_for(&task),"sortie":sortie,"after":[prerequisite],"reason":"Wait for prerequisite.","resume_when":"Prerequisite accepted.","uncertain":false}),
    );
    w.apply(
        "take-waiting-main",
        "worker-a",
        json!({"operation":"take","task":task,"expected":w.basis_for(&task)}),
    );
    w.apply(
        "legacy-after-waiting-take",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Post-take main comment must not be the handover."}),
    );
    forget_recorded_route(&w, "legacy-after-waiting-take");
    w.apply(
        "bind-b-after-waiting-take",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-before-waiting-take");
    assert_eq!(handover[0]["origin"], "last");
}

#[test]
fn a_legacy_comment_after_a_recovered_return_is_main_routed() {
    let w = Workspace::new();
    let _main_thread = crate::conversation::start(&w);
    let task = w.apply(
        "recovered-task",
        "commander",
        json!({"operation":"open","title":"Recovered task","body":"Work.","requirements":"None.","session":"worker-b","consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    let current = w.show();
    let row = current["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "assign-before-recovery",
        "commander",
        json!({"operation":"assign","thread":thread,"generation":row["generation"],"expected":row["basis"]["task"]["expected"],"session":"worker-b","reason":"Keep worker route before recovery"}),
    );
    let db = rusqlite::Connection::open(w.store.join("journal.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let through: i64 = db
        .query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM workspace_comments WHERE thread=?1",
            [&thread],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "INSERT OR IGNORE INTO workspace_returns(thread,session,through_sequence) VALUES (?1,'worker-b',?2)",
        rusqlite::params![thread, through],
    )
    .unwrap();
    db.execute(
        "UPDATE workspace_threads SET session='worker-a',route_role='main' WHERE id=?1",
        [&thread],
    )
    .unwrap();
    drop(db);
    w.apply(
        "legacy-after-recovery",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Legacy note after recovered return."}),
    );
    forget_recorded_route(&w, "legacy-after-recovery");
    w.apply(
        "bind-b-after-recovery",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-after-recovery");
    assert_eq!(handover[0]["origin"], "last");
}

#[test]
fn a_take_after_revision_keeps_the_legacy_main_route() {
    let w = Workspace::new();
    let _main_thread = crate::conversation::start(&w);
    let prerequisite = w.apply(
        "revise-prerequisite",
        "commander",
        json!({"operation":"open","title":"Prerequisite","body":"Work.","requirements":"None.","session":null,"consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let prereq_take = w.apply(
        "revise-take-prerequisite",
        "worker-a",
        json!({"operation":"take","task":prerequisite,"expected":w.basis_for(&prerequisite)}),
    );
    let prereq_sortie = prereq_take["result"]["key"].as_str().unwrap().to_owned();
    w.apply(
        "revise-report-prerequisite",
        "worker-a",
        json!({"operation":"report","task":prerequisite,"expected":w.basis_for(&prerequisite),"sortie":prereq_sortie,"summary":"Prerequisite done.","evidence":[{"reference":"fixture","observation":"Prerequisite work observed."}]}),
    );
    w.apply(
        "revise-accept-prerequisite",
        "commander",
        json!({"operation":"assess","task":prerequisite,"expected":w.basis_for(&prerequisite),"report":"ws-revise-report-prerequisite","verdict":"accept","summary":"Accepted.","evidence":[{"reference":"fixture","observation":"Counterexample: Prerequisite remains unaccepted.\nRuled out by the accepted prerequisite report."}]}),
    );
    let task = w.apply(
        "revise-waiting-task",
        "commander",
        json!({"operation":"open","title":"Revise waiting task","body":"Work.","requirements":"None.","session":null,"consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    let taken = w.apply(
        "revise-take-ready",
        "worker-a",
        json!({"operation":"take","task":task,"expected":w.basis_for(&task)}),
    );
    let sortie = taken["result"]["key"].as_str().unwrap().to_owned();
    w.apply(
        "revise-wait",
        "worker-a",
        json!({"operation":"wait","task":task,"expected":w.basis_for(&task),"sortie":sortie,"after":[prerequisite],"reason":"Wait.","resume_when":"Prerequisite accepted.","uncertain":false}),
    );
    w.apply(
        "revise-return-ready",
        "commander",
        json!({"operation":"revise","task":task,"expected":w.basis_for(&task),"title":"Revise waiting task","requirements":"None.","consumer":"commander","reason":"Back to ready"}),
    );
    w.apply(
        "revise-take-ready-again",
        "worker-a",
        json!({"operation":"take","task":task,"expected":w.basis_for(&task)}),
    );
    w.apply(
        "revise-legacy-after-take",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Legacy main note after revised take."}),
    );
    forget_recorded_route(&w, "revise-legacy-after-take");
    w.apply(
        "revise-bind-b",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "revise-legacy-after-take");
    assert_eq!(handover[0]["origin"], "last");
}

#[test]
fn a_marked_handover_without_a_recorded_route_still_surfaces() {
    let w = Workspace::new();
    let thread = crate::conversation::start(&w);
    w.apply(
        "legacy-marked-handover",
        "worker-a",
        json!({"operation":"comment","thread":thread,"handover":true,"body":"Marked legacy handover."}),
    );
    forget_recorded_route(&w, "legacy-marked-handover");
    w.apply(
        "bind-b-marked-legacy",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-marked-handover");
    assert_eq!(handover[0]["origin"], "marked");
}

#[test]
fn a_recovered_legacy_route_is_stable_across_a_later_assignment() {
    let w = Workspace::new();
    let _main_thread = crate::conversation::start(&w);
    let task = w.apply(
        "recovered-stable-task",
        "commander",
        json!({"operation":"open","title":"Recovered stable task","body":"Work.","requirements":"None.","session":"worker-b","consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    let db = rusqlite::Connection::open(w.store.join("journal.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let through: i64 = db
        .query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM workspace_comments WHERE thread=?1",
            [&thread],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "INSERT OR IGNORE INTO workspace_returns(thread,session,through_sequence) VALUES (?1,'worker-b',?2)",
        rusqlite::params![thread, through],
    )
    .unwrap();
    db.execute(
        "UPDATE workspace_threads SET session='worker-a',route_role='main' WHERE id=?1",
        [&thread],
    )
    .unwrap();
    drop(db);
    w.apply(
        "legacy-after-recovery-before-assign",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Legacy main note before later assignment."}),
    );
    forget_recorded_route(&w, "legacy-after-recovery-before-assign");
    let current = w.show();
    let row = current["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "assign-after-recovered-comment",
        "commander",
        json!({"operation":"assign","thread":thread,"generation":row["generation"],"expected":row["basis"]["task"]["expected"],"session":"worker-b","reason":"Assign after recovered comment"}),
    );
    w.apply(
        "bind-b-after-recovered-assign",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-after-recovery-before-assign");
    assert_eq!(handover[0]["origin"], "last");
}

#[test]
fn a_recovered_legacy_route_survives_an_earlier_and_later_assignment() {
    let w = Workspace::new();
    let _main_thread = crate::conversation::start(&w);
    let task = w.apply(
        "recovered-combined-task",
        "commander",
        json!({"operation":"open","title":"Recovered combined task","body":"Work.","requirements":"None.","session":"worker-b","consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    let current = w.show();
    let row = current["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "assign-before-combined-recovery",
        "commander",
        json!({"operation":"assign","thread":thread,"generation":row["generation"],"expected":row["basis"]["task"]["expected"],"session":"worker-b","reason":"Assign before recovery"}),
    );
    let db = rusqlite::Connection::open(w.store.join("journal.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let through: i64 = db
        .query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM workspace_comments WHERE thread=?1",
            [&thread],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "INSERT OR IGNORE INTO workspace_returns(thread,session,through_sequence) VALUES (?1,'worker-b',?2)",
        rusqlite::params![thread, through],
    )
    .unwrap();
    db.execute(
        "UPDATE workspace_threads SET session='worker-a',route_role='main' WHERE id=?1",
        [&thread],
    )
    .unwrap();
    drop(db);
    w.apply(
        "legacy-after-combined-recovery",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Legacy main note between assignments."}),
    );
    forget_recorded_route(&w, "legacy-after-combined-recovery");
    let current = w.show();
    let row = current["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "assign-after-combined-recovery",
        "commander",
        json!({"operation":"assign","thread":thread,"generation":row["generation"],"expected":row["basis"]["task"]["expected"],"session":"worker-b","reason":"Assign after recovered note"}),
    );
    w.apply(
        "bind-b-after-combined",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-after-combined-recovery");
    assert_eq!(handover[0]["origin"], "last");
}

#[test]
fn a_normal_return_does_not_make_a_later_worker_comment_a_handover() {
    let w = Workspace::new();
    let main_thread = crate::conversation::start(&w);
    w.apply(
        "normal-return-legacy-handover",
        "worker-a",
        json!({"operation":"comment","thread":main_thread,"body":"Legacy handover before worker return."}),
    );
    forget_recorded_route(&w, "normal-return-legacy-handover");
    let task = w.apply(
        "normal-return-task",
        "commander",
        json!({"operation":"open","title":"Returned task","body":"Work.","requirements":"None.","session":"worker-b","consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    let row = w.show()["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "return-to-main-normal",
        "commander",
        json!({"operation":"return_thread","thread":thread,"session":"worker-b","generation":row["generation"]}),
    );
    let row = w.show()["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "assign-away-normal",
        "commander",
        json!({"operation":"assign","thread":thread,"generation":row["generation"],"expected":row["basis"]["task"]["expected"],"session":"worker-b","reason":"Back to worker"}),
    );
    w.apply(
        "worker-route-legacy-comment",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Instruction on a worker route must not replace handover."}),
    );
    forget_recorded_route(&w, "worker-route-legacy-comment");
    let row = w.show()["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == thread.as_str())
        .unwrap()
        .clone();
    w.apply(
        "return-later-normal",
        "commander",
        json!({"operation":"return_thread","thread":thread,"session":"worker-b","generation":row["generation"]}),
    );
    w.apply(
        "bind-b-normal-return",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "normal-return-legacy-handover");
    assert_eq!(handover[0]["origin"], "last");
}
