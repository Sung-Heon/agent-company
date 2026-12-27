use super::*;

#[test]
fn retract_ends_only_the_named_occurrence_and_a_retry_is_harmless() {
    let w = Store::new();
    w.start(&["manage", "work"]);
    w.apply(
        "rows",
        "worker-a",
        json!({"operation":"observe","valid_seconds":3600,"readings":[
            {"subject":"A","level":"attention","summary":"first"},
            {"subject":"B","level":"attention","summary":"second"},
            {"subject":"C","level":"ok","summary":"third"}
        ]}),
    );
    let open = |subject: &str| -> i64 {
        w.db.query_row("SELECT COUNT(*) FROM workspace_occurrences WHERE source=?1 AND subject=?2 AND ended_at IS NULL", ["worker-a", subject], |row| row.get(0)).unwrap()
    };
    assert_eq!((open("A"), open("B")), (1, 1));
    let shown = |subject: &str| {
        let mut all = threads::duty::all(&w.db).unwrap();
        threads::duty::attach(&w.db, &mut all).unwrap();
        let mut found = all
            .into_iter()
            .filter(|c| c.subject == subject && c.session == "worker-a");
        found
            .next()
            .map(|condition| serde_json::to_value(condition).unwrap())
    };
    let has = |subject: &str| shown(subject).is_some();
    let before = shown("B");
    let edit = json!({"operation":"observe","valid_seconds":3600,
        "edit_reading":{"reporter":"worker-a","report_sequence":readings::report_sequence(&w.db, "worker-a").unwrap(),"present":true},
        "readings":[{"subject":"B","level":"attention","summary":"changed"}]});
    let retract = |subjects: Value| json!({"operation":"retract","subjects":subjects});
    let many: Vec<_> = (0..51).map(|i| format!("S{i}")).collect();
    assert!(
        w.reject("many", "worker-a", retract(json!(many)))
            .contains("at most 50 readings")
    );
    assert!(
        w.reject("dup", "worker-a", retract(json!(["A", "A"])))
            .contains("appears once")
    );
    let one = w.apply("one", "worker-a", retract(json!(["A"])));
    assert_eq!(one["result"]["removed"], json!(["A"]), "{one}");
    assert!(!has("A"));
    assert_eq!((open("A"), open("B")), (0, 1));
    assert_eq!(shown("B"), before);
    assert!(has("C"));
    for (key, subjects) in [("two", json!(["A"])), ("none", json!([]))] {
        let again = w.apply(key, "worker-a", retract(subjects));
        assert_eq!(again["result"]["removed"], json!([]), "{again}");
    }
    // A and B were on the same report. Only B remains editable.
    let mut removed = edit.clone();
    removed["readings"][0]["subject"] = json!("A");
    assert!(
        w.reject("removed", "worker-a", removed)
            .contains("report changed")
    );
    let receipt = w.apply("edit", "worker-a", edit.clone());
    assert_eq!(w.apply("edit", "worker-a", edit), receipt);
    assert!(!has("A"));
    assert_eq!(shown("B").unwrap()["summary"], "changed");
    assert_eq!(shown("C").unwrap()["summary"], "third");
}
