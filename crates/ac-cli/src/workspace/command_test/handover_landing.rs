use super::{Workspace, task_thread};
use serde_json::json;

#[test]
fn an_automatic_landing_comment_does_not_replace_the_previous_mains_handover() {
    let w = Workspace::new();
    let main_thread = crate::conversation::start(&w);
    w.apply(
        "legacy-main-handover",
        "worker-a",
        json!({"operation":"comment","thread":main_thread,"body":"Legacy handover on the main route."}),
    );
    let task = w.apply(
        "main-route-task",
        "commander",
        json!({"operation":"open","title":"Main task","body":"Work.","requirements":"None.","session":null,"consumer":"commander"}),
    )["result"]["object"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = task_thread(&w, &task);
    w.apply(
        "landing-repair",
        "worker-a",
        json!({"operation":"comment","thread":thread,"body":"Automatic landing repair status."}),
    );
    let db = rusqlite::Connection::open(w.store.join("journal.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let changed = db
        .execute(
            "UPDATE workspace_requests SET receipt=json_set(receipt,'$.origin','landing')
             WHERE key='landing-repair'",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    drop(db);
    w.apply(
        "bind-b-after-landing",
        "worker-b",
        crate::conversation::binding(1, "worker-b"),
    );
    let view = w.show_as("worker-b");
    let handover = view["main_brief"]["handover"].as_array().unwrap();
    assert_eq!(handover.len(), 1, "{handover:?}");
    assert_eq!(handover[0]["id"], "legacy-main-handover");
    assert_eq!(handover[0]["origin"], "last");
}
