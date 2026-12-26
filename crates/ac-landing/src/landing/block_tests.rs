use super::*;
use rusqlite::Connection;

#[test]
fn blocking_a_report_releases_the_lane_and_keeps_its_reason() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE landing_checks(report TEXT PRIMARY KEY, snapshot TEXT NOT NULL);
         CREATE TABLE landing_install_fence(task TEXT PRIMARY KEY, report TEXT NOT NULL, merged_commit TEXT NOT NULL);
         INSERT INTO landing_install_fence VALUES('t','r','1');",
    )
    .unwrap();
    let work = Work {
        task: "t".into(),
        report: "r".into(),
        commit: "1".repeat(40),
    };
    db.execute(
        "INSERT INTO landing_checks VALUES('r', '{\"publishing\":true,\"head\":\"h\"}')",
        [],
    )
    .unwrap();
    block(&db, &work, "could not resolve commit").unwrap();
    let saved: String = db
        .query_row(
            "SELECT snapshot FROM landing_checks WHERE report='r'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["blocked"], "could not resolve commit");
    assert_eq!(saved["head"], "h");
    release_fence(&db, &work).unwrap();
    let fences = "DELETE FROM landing_install_fence";
    assert_eq!(db.execute(fences, []).unwrap(), 0);
    let until = saved["blocked_until"].as_u64().unwrap();
    assert!(until.abs_diff(now_ms() / 1000 + 300) < 60, "{until}");
    let pass = checks::Pass::default();
    let now = serde_json::json!({"blocked":"reason","blocked_until": u64::MAX});
    let priority = pass
        .priority(None, std::path::Path::new("."), "m", &work, &now)
        .unwrap();
    assert!(matches!(priority, checks::Priority::Parked(None)));
    let expired = serde_json::json!({"blocked":"reason","blocked_until": 1});
    assert!(matches!(
        pass.priority(None, std::path::Path::new("."), "m", &work, &expired)
            .unwrap(),
        checks::Priority::Eligible(_)
    ));
}
