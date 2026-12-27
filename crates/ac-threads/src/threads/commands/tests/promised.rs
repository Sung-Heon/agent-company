use super::*;

fn shown(w: &Store) -> Value {
    let threads = threads::all(&w.db).unwrap();
    let promises = promises::project(&w.db, &threads).unwrap();
    let outcomes = promises::outcomes(&w.db, &threads).unwrap();
    json!({"promises":promises,"message_outcomes":outcomes})
}

#[test]
fn promise_and_message_outcomes_are_source_linked_and_resolve_once() {
    let w = Store::new();
    let main = w.start(&EVERY);
    let promise = json!({"operation":"promise","thread":main,"source":"intent","body":"I will verify the first-use journey.","deadline":"1900-12-20T00:00:00Z"});
    w.reject("human-promise", "commander", promise.clone());
    let mut invalid = promise.clone();
    invalid["source"] = json!("commission");
    w.reject("wrong-source", "worker-a", invalid);
    let mut invalid_date = promise.clone();
    invalid_date["deadline"] = json!("next week");
    w.reject("bad-deadline", "worker-a", invalid_date.clone());
    invalid_date["deadline"] = json!("2026-02-30T00:00:00Z");
    w.reject("impossible-deadline", "worker-a", invalid_date);
    w.apply("promise-one", "worker-a", promise);
    let view = shown(&w);
    assert_eq!(view["promises"][0]["status"], "open");
    assert_eq!(view["promises"][0]["overdue"], true);
    assert_eq!(view["message_outcomes"][0]["source"], "intent");
    assert_eq!(view["message_outcomes"][0]["kind"], "answered");
    assert_eq!(view["message_outcomes"][0]["reference"], "promise-one");
    assert_eq!(
        w.text("SELECT id FROM workspace_comments WHERE actor='worker-a' ORDER BY sequence DESC"),
        "promise-one"
    );
    let original_digest = view["promises"][0]["source_digest"].clone();
    w.apply("amend-promise", "worker-a", json!({"operation":"amend","thread":main,"comment":"promise-one","body":"I will verify the amended journey."}));
    w.apply("amend-source", "commander", json!({"operation":"amend","thread":main,"comment":"intent","body":"Please verify the revised journey."}));
    let amended = shown(&w);
    assert_eq!(
        amended["promises"][0]["body"],
        "I will verify the amended journey."
    );
    assert_eq!(amended["promises"][0]["source_digest"], original_digest);
    let resolve = json!({"operation":"resolve_promise","thread":main,"promise":"promise-one","evidence":"0123456789abcdef0123456789abcdef01234567","reason":null});
    let mut fake_evidence = resolve.clone();
    fake_evidence["evidence"] = json!("x");
    w.reject("fake-evidence", "worker-a", fake_evidence);
    w.reject("other-author", "worker-b", resolve.clone());
    w.apply("resolve-one", "worker-a", resolve.clone());
    w.reject("resolve-twice", "worker-a", resolve);
    assert_eq!(shown(&w)["promises"][0]["status"], "fulfilled");
    assert_eq!(shown(&w)["promises"][0]["overdue"], false);
    w.apply("outcome-answer", "worker-a", json!({"operation":"message_outcome","thread":main,"source":"intent","kind":"answered","reference":"promise-one"}));
    w.reject("outcome-human", "worker-a", json!({"operation":"message_outcome","thread":main,"source":"intent","kind":"declined","reference":"intent"}));
    let interpret = json!({"operation":"interpret","thread":main,"basis":w.basis(&main),"mission":null,"mission_revision":null,"title":"First use works","intent":"Make the actual conversation journey usable without per-case operator dispatch.","source":w.source(),"reason":"Interpret the preserved standing intent"});
    let mission = w.apply("goal", "worker-a", interpret)["result"]["object"].clone();
    let work = || json!({"operation":"work","thread":main,"basis":w.basis(&main),"mission":mission,"mission_revision":1,"title":"Repair the observed journey","requirements":"Retain the failure control and verify the consumer path.","consumer":"worker-b","session":null});
    let task = w.apply("work", "worker-a", work())["result"]["object"].clone();
    w.apply("outcome-work", "worker-a", json!({"operation":"message_outcome","thread":main,"source":"intent","kind":"work","reference":task}));
    let reply = |body: &str, source: &str, reason: Value| json!({"operation":"comment","thread":main,"body":body,"in_reply_to":source,"outcome":"declined","reason":reason});
    w.apply(
        "direct-reply",
        "worker-a",
        reply("I cannot do that.", "intent", json!("Service down.")),
    );
    w.reject("no-reason", "worker-a", reply("No.", "intent", Value::Null));
    w.reject(
        "bad-source",
        "worker-a",
        reply("Rolled back.", "direct-reply", json!("Not a request.")),
    );
    let mut command = work();
    command["in_reply_to"] = json!("intent");
    let direct = w.apply("direct-work", "worker-a", command)["result"]["object"].clone();
    let outcomes = shown(&w)["message_outcomes"].clone();
    let outcomes: Vec<_> = outcomes
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["kind"].clone(),
                o["reference"].clone(),
                o["reason"].clone(),
            )
        })
        .collect();
    let row = |kind: &str, reference: Value, reason: Value| (json!(kind), reference, reason);
    assert_eq!(
        outcomes,
        [
            row("answered", json!("promise-one"), Value::Null),
            row("answered", json!("promise-one"), Value::Null),
            row("work", json!(task), Value::Null),
            row("declined", json!("direct-reply"), json!("Service down.")),
            row("work", direct, Value::Null),
        ]
    );
}
