use super::*;

#[test]
fn a_posted_verdict_stands_in_only_for_a_silent_main_on_a_routine_report() {
    let (tmp, gh) = site();
    let (dir, gh) = (tmp.path(), github(&gh));
    let work = queued();
    let candidate = candidate(&work, false);
    let mut silent = workspace();
    let report = &mut silent["journal"]["tasks"][0]["reports"][0];
    report["commit"] = json!(TRIAL);
    report["evidence"] = json!([{"reference":"ac:queue","observation":"routine"}]);
    silent["comments"] = json!([]);
    silent["main_decisions"] = json!([]);
    silent["main_quiet_ms"] = json!(1_200_000);
    let at = "2026-12-11T00:01:00Z";
    let posted = json!({"id":12,"user":{"login":"spilist"},"created_at":at,"updated_at":at,
        "performed_via_github_app":{"id":1_144_995}});
    let run = |verdict: &str, field: &str, value: Value| {
        let (mut view, mut comment) = (silent.clone(), posted.clone());
        comment["body"] = json!(ready_review(&format!("No blockers.\n{verdict}")));
        for channel in ["reviews", "inline"] {
            store(dir, channel, json!([]));
        }
        match field {
            "reviews" | "inline" => store(dir, field, value),
            "evidence" => view["journal"]["tasks"][0]["reports"][0][field] = value,
            _ if posted.get(field).is_some() => comment[field] = value,
            _ => view[field] = value,
        }
        store(dir, "comments", json!([comment]));
        let source = Source::Queue(&candidate);
        submit(&gh, &dir.join("hold"), "task", 7, false, source, || {
            Ok(view.clone())
        })
    };
    let merge = "Verdict: merge";
    assert_eq!(run(merge, "questions", json!([])).unwrap()["ready"], true);
    let changes = run("Verdict: changes", "questions", json!([])).unwrap_err();
    assert!(changes.is::<Blocker>() && changes.to_string().contains("Verdict: changes"));
    let question = json!([{"id":"q","thread":"task","actor":"commander","respondent":"commander",
        "state":"open","current":true,"options":[],"answer":null}]);
    for (verdict, field, value) in [
        ("", "questions", json!([])),
        ("Verdict: merge\nVerdict: changes", "questions", json!([])),
        ("Verdict: block", "questions", json!([])),
        (merge, "performed_via_github_app", Value::Null),
        (merge, "updated_at", json!("2026-12-11T00:02:00Z")),
        (merge, "reviews", json!([{"id":77}])),
        (merge, "inline", json!([{"id":77}])),
        (merge, "main_quiet_ms", json!(1_199_999)),
        (merge, "main_decisions", json!([["task", "report"]])),
        (
            merge,
            "evidence",
            json!([{"reference":"ac:queue","observation":"decision"}]),
        ),
        (merge, "questions", question),
    ] {
        let waits = run(verdict, field, value).unwrap();
        assert_eq!(waits["review_wait"], true, "{verdict} {field}: {waits}");
    }
}
