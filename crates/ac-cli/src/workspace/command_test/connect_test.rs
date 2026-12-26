use super::*;
use crate::success;

const HAND: &str = "thread-by-hand";

fn call(w: &Workspace, tail: &str, body: Option<Value>) -> (u16, Value) {
    let (url, key) = (format!("{}/api/connect{tail}", w.endpoint), w.authorization("commander"));
    let mut response = match body {
        Some(body) => w.http.post(url).header("Authorization", key).send_json(body),
        None => w.http.get(url).header("Authorization", key).call(),
    }.unwrap();
    (response.status().as_u16(), response.body_mut().read_json().unwrap())
}

fn connect(w: &Workspace, key: &str, thread: &str, provider: &str) -> (u16, Value) {
    call(w, "", Some(json!({"key":key,"thread":thread,"pane":"%1","provider_session":provider})))
}

fn route(w: &Workspace, id: &str) -> Value {
    w.show()["threads"].as_array().unwrap().iter().find(|one| one["id"] == id).unwrap().clone()
}

fn leave(w: &Workspace, key: &str, id: &str) {
    let at = route(w, id);
    w.apply(key, "commander", json!({"operation":"return_thread","thread":id,"generation":at["generation"],"session":at["session"]}));
}

fn now() -> String {
    std::thread::sleep(Duration::from_millis(5));
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let at = db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |row| row.get(0)).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    at
}

fn typed(text: &str) -> Value {
    let at = now();
    json!({"isSidechain":false,"promptId":"p","type":"user","message":{"role":"user","content":text},"origin":{"kind":"human"},"turnOrigin":"human",
        "uuid":format!("typed-{at}"),"timestamp":at,"userType":"external","entrypoint":"cli","cwd":"/work","sessionId":HAND,"version":"2.1.337"})
}

fn answered(text: &str) -> Value {
    let at = now();
    json!({"type":"assistant","isSidechain":false,"uuid":format!("said-{at}"),"sessionId":HAND,"timestamp":at,
        "message":{"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":text}]}})
}

fn import(w: &Workspace, rows: &[Value]) {
    let path = w.directory.path().join("hand.jsonl");
    std::fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_ac"));
    success(command.args(["conversations", "import", "claude"]).arg(&w.store).arg(&path).output().unwrap());
}

fn bodies(w: &Workspace, thread: &str) -> Vec<String> {
    let view = w.show();
    let comments = view["comments"].as_array().unwrap().iter().filter(|one| one["thread"] == thread);
    comments.map(|one| one["body"].as_str().unwrap().to_owned()).collect()
}

fn copied(w: &Workspace, thread: &str, last: &str) {
    until(last, || bodies(w, thread).contains(&last.to_owned()).then_some(()));
}

fn page(w: &Workspace, thread: &str, body: &str) {
    w.apply(&body.replace(' ', "-"), "commander", json!({"operation":"comment","thread":thread,"body":body}));
}

fn talk(w: &Workspace, body: &str) -> String {
    let command = json!({"operation":"discuss","target":{"kind":"main"},"body":body,"session":null});
    w.apply(&body.replace(' ', "-"), "commander", command)["result"]["thread"].as_str().unwrap().to_owned()
}

fn hand_opened() -> (Workspace, Overlord) {
    let mut w = Workspace::empty();
    let can = json!({"delivery":"typed","cwd":"/work/board"});
    let stand = Overlord::start(&w, vec![
        pane("%1", "claude", HAND, "idle", can.clone()),
        pane("%2", "codex", "thread-shared", "idle", json!({"delivery":"typed","state_approx":true})),
        pane("%3", "agy", "thread-agy", "idle", json!({"delivery":"none"})),
        pane("%4", "claude", "thread-main", "working", can),
        pane("%5", "shell", "", "idle", json!({"session_id":null})),
    ]);
    w.start();
    w.apply("main", "commander", json!({"operation":"register","session":"main","engine":"claude","provider_session":"thread-main","label":"main"}));
    talk(&w, "Seed");
    let source = w.show()["comments"][0]["source"].clone();
    w.apply("commission", "commander", json!({"operation":"commission","role":"main","sessions":["main"],"scope":{"kind":"company"},"capabilities":["manage","work"],"source":source,"reason":"Fixture main"}));
    let mut key = Command::new(env!("CARGO_BIN_EXE_ac"));
    assert!(key.args(["workspace", "key"]).arg(&w.store).arg("main").output().unwrap().status.success());
    w.apply("bind", "main", json!({"operation":"bind","commission":"commission","generation":0,"session":"main","reason":"Fixture main","evidence":[{"reference":"fixture","observation":"Main is registered"}]}));
    (w, stand)
}

#[test]
fn only_what_a_connected_terminal_heard_and_answered_while_connected_stays_in_its_conversation() {
    let (mut w, stand) = hand_opened();
    let (first, second) = (talk(&w, "First talk"), talk(&w, "Second talk"));
    let view = w.show();
    let opening = view["comments"].as_array().unwrap().iter().find(|one| one["id"] == "First-talk").unwrap();
    w.apply("heard", "main", json!({"operation":"acknowledge","thread":first,"comment":"First-talk","digest":opening["source"]["snapshot"]}));
    w.apply("old", "main", json!({"operation":"comment","thread":first,"body":"Old answer"}));
    let mut log = vec![typed("Before"), answered("Before answer"), typed("Asked before")];
    assert_eq!(connect(&w, "one", &first, HAND).0, 200);
    assert_eq!(route(&w, &first)["connected"], true);
    let owed = |w: &Workspace| w.show()["owed_replies"].to_string().contains(&first);
    assert!(!owed(&w), "main already answered what came before");
    log.push(answered("Answer to words from before"));
    page(&w, &first, "From the page");
    let holds = |post: &Value, text: &str| post["text"].as_str().unwrap().contains(text);
    let sent = until("the typed message", || stand.posts(200).into_iter().find(|post| holds(post, "From the page")));
    assert_eq!((&sent["pane"], &sent["expect_session_id"]), (&json!("%1"), &json!(HAND)));
    assert!(holds(&sent, "Answer here") && !holds(&sent, "ac workspace reply"), "{sent}");
    assert!(!stand.posts(200).iter().any(|post| holds(post, "First talk") || holds(post, "Old answer")), "main handled these");
    w.stop();
    log.extend([typed(sent["text"].as_str().unwrap()), answered("Page answer"), typed("Inside"), answered("Inside answer"), typed("Asked at the end")]);
    import(&w, &log);
    w.start();
    copied(&w, &first, "Asked at the end");
    assert!(!owed(&w), "answered in the terminal");
    leave(&w, "leave-one", &first);
    let view = w.show();
    let waiting = view["delivery"]["pending"].as_array().unwrap().iter().find(|one| one["thread"] == first).unwrap()["messages"].to_string();
    assert!(waiting.contains("Asked at the end") && !waiting.contains("From the page"), "{waiting}");
    assert!(!view["main_brief"]["instructions"].to_string().contains("Inside") && !owed(&w));

    log.extend([answered("Answered after leaving"), typed("In the gap"), answered("Gap answer")]);
    let session = view["sessions"].as_array().unwrap().iter().find(|one| one["provider_session"] == HAND).unwrap()["id"].clone();
    w.apply("ordinary", "commander", json!({"operation":"assign","thread":second,"generation":route(&w, &second)["generation"],"expected":null,"session":session,"reason":"Not the connect action"}));
    log.push(typed("While only assigned"));
    leave(&w, "leave-ordinary", &second);
    assert_eq!(connect(&w, "two", &second, HAND).0, 200);
    log.extend([typed("Second time"), answered("Second answer")]);
    import(&w, &log);
    copied(&w, &second, "Second answer");
    assert_eq!(bodies(&w, &second), ["Second talk", "Second time", "Second answer"]);
    assert_eq!(bodies(&w, &first), ["First talk", "Old answer", "From the page", "Page answer", "Inside", "Inside answer", "Asked at the end"]);
}

#[test]
fn disconnecting_waits_for_text_being_typed_and_nothing_is_typed_after_it() {
    let (w, stand) = hand_opened();
    let thread = talk(&w, "Talk");
    stand.holds(true);
    assert_eq!(connect(&w, "one", &thread, HAND).0, 200);
    stand.asked();
    page(&w, &thread, "While typing");
    assert!(!w.directory.path().join("run/agent-company/pending").join(HAND).exists(), "a hook hands it nothing");
    std::thread::scope(|scope| {
        let leaving = scope.spawn(|| leave(&w, "leave", &thread));
        std::thread::sleep(Duration::from_millis(1500));
        let early = leaving.is_finished();
        stand.holds(false);
        leaving.join().unwrap();
        assert!(!early, "the disconnect answered while text was still being typed");
    });
    page(&w, &thread, "After leaving");
    stand.rounds();
    assert_eq!(stand.posts(200).len(), 1);
}

#[test]
fn a_window_that_cannot_connect_says_why_and_is_refused() {
    let (w, stand) = hand_opened();
    let (thread, other) = (talk(&w, "Talk"), talk(&w, "Other"));
    let (_, listed) = call(&w, &format!("?thread={thread}"), None);
    let why: Vec<&str> = listed["panes"].as_array().unwrap().iter().map(|one| one["obstacle"].as_str().unwrap_or_default()).collect();
    assert!(matches!(why[..], ["", shared, agy, main] if shared.contains("does not say for certain") && agy.contains("cannot type into agy") && main.contains("main's own session")), "{listed}");
    let refused = |key: &str, thread: &str, provider: &str, why: &str| {
        let (status, body) = connect(&w, key, thread, provider);
        assert!(status == 409 && body["error"].as_str().unwrap().contains(why), "{status} {body}");
    };
    refused("changed", &thread, "thread-shown-earlier", "no longer runs");
    w.apply("task", "commander", json!({"operation":"open","title":"Task","body":"Do.","requirements":"Done.","consumer":"commander","session":null}));
    refused("task", "ws-task-task", HAND, "cannot take a terminal");
    assert_eq!(connect(&w, "one", &thread, HAND).0, 200);
    refused("twice", &other, HAND, "already receives");
    let session = route(&w, &thread)["session"].clone();
    leave(&w, "leave", &thread);
    w.apply("grant", "commander", json!({"operation":"grant","session":session,"scope":{"kind":"company"},"capabilities":["work"],"source":w.show()["comments"][0]["source"],"reason":"Fixture grant"}));
    refused("granted", &thread, HAND, "under a grant");
    stand.set(vec![pane("%1", "claude", HAND, "idle", json!({"delivery":"typed","state_approx":true}))]);
    refused("vague", &thread, HAND, "does not say for certain");
}
