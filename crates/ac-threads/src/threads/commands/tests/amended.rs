use super::*;

#[test]
fn an_amendment_belongs_to_its_message_and_moment_and_never_replaces_a_text_its_author_did_not_read()
 {
    let w = Store::new();
    let thread = w.start(&EVERY);
    let amend = |thread: &str, comment: &str, body: &str| json!({"operation":"amend","thread":thread,"comment":comment,"body":body});
    let body = || w.text("SELECT body FROM workspace_comments WHERE id='intent'");
    let other = w.apply(
        "other",
        "commander",
        json!({"operation":"discuss","target":{"kind":"main"},"body":"Elsewhere","session":null}),
    )["result"]["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    w.reject(
        "wrong-conversation",
        "commander",
        amend(&other, "intent", "Moved"),
    );
    w.reject("blank", "commander", amend(&thread, "intent", " \n "));
    let original = body();
    let fix = amend(&thread, "intent", "Fixed");
    let receipt = w.apply("fix", "commander", fix.clone());
    assert_eq!(w.apply("fix", "commander", fix.clone()), receipt);
    let amended = amendments::latest(&w.db, "intent").unwrap().unwrap();
    assert_eq!(amended.at, receipt["recorded_at"]);
    let stored: (String, String, String) = w
        .db
        .query_row(
            "SELECT json_extract(source,'$.record.amends'),json_extract(source,'$.timestamp'),recorded_at FROM workspace_amendments WHERE id='fix'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    let at = receipt["recorded_at"].as_str().unwrap().to_owned();
    assert_eq!(stored, ("intent".into(), at.clone(), at));
    let logged = w.text("SELECT request FROM workspace_requests WHERE key='fix'");
    assert!(
        !logged.contains("expected_digest"),
        "a correction stored before this field existed must still replay: {logged}"
    );
    let save = |body: &str, read: &str| {
        let mut save = amend(&thread, "intent", body);
        save["expected_digest"] = json!(read);
        save
    };
    let stale = save("Stale save", w.source()["snapshot"].as_str().unwrap());
    w.reject("stale-save", "commander", stale);
    let current = save("Fixed second", &amended.digest);
    w.apply("current-save", "commander", current);
    let amended = amendments::latest(&w.db, "intent").unwrap().unwrap();
    assert_eq!(amended.body, "Fixed second");
    assert_eq!((amended.original, body()), (original.clone(), original));
}
