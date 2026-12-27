use super::*;

#[test]
fn a_request_is_refused_by_its_key_its_destination_or_a_step_this_crate_does_not_own() {
    let w = Store::new();
    let main = w.start(&EVERY);
    let refused = |key: &str, actor: &str, command: Value, says: &str| {
        let error = w.reject(key, actor, command);
        assert!(error.contains(says), "{key}: {error}");
    };
    let say = || json!({"operation":"comment","thread":main,"body":"Noted."});
    refused(&"k".repeat(97), "worker-a", say(), "at most 96 bytes");
    refused("terminal-1", "worker-a", say(), "copied terminal words");
    w.apply("grant", "commander", json!({"operation":"grant","session":"worker-b","scope":{"kind":"target","key":"main"},"capabilities":["create"],"source":w.source(),"reason":"Fixture"}));
    let mission = w.goal(&main);
    let work = |field: &str, value: Value| {
        let mut work = w.work(&main, &mission);
        work[field] = value;
        work
    };
    let own = || work("session", Value::Null);
    refused(
        "no-mandate",
        "worker-b",
        own(),
        "its own applicable authority",
    );
    let elsewhere = work("repository", json!("unknown"));
    refused("no-repository", "worker-a", elsewhere, "not registered");
    refused(
        "no-consumer",
        "worker-a",
        work("consumer", json!("nobody")),
        "",
    );
    let above = "above the conversations";
    refused(
        &format!("next-{}", "0".repeat(48)),
        "worker-a",
        own(),
        above,
    );
    let digest = &w.source()["snapshot"];
    let read = json!({"operation":"acknowledge","thread":main,"comment":"intent","digest":digest});
    refused("read", "worker-a", read, above);
    w.apply("work", "worker-a", own());
}
