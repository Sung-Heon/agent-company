use super::*;
use rusqlite::Params;

fn plan(db: &Connection, query: &str, params: impl Params) -> Vec<String> {
    let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {query}")).unwrap();
    let lines = plan.query_map(params, |r| r.get(3)).unwrap();
    lines.collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn an_owed_reply_is_resolved_only_by_its_owner_with_a_reason_and_for_the_current_text() {
    let w = Store::new();
    let main = w.start(&EVERY);
    let owed = || {
        let rows = owed::all(&w.db).unwrap().into_iter();
        let mut rows = rows.map(|row| serde_json::to_value(row).unwrap());
        rows.find(|o| o["thread"] == main)
    };
    let resolve = |owed: &Value, reason: &str| json!({"operation":"resolve_reply","thread":main,"source":owed["comment"],"digest":owed["digest"],"reason":reason});
    let say = |key: &str, actor: &str| {
        w.apply(
            key,
            actor,
            json!({"operation":"comment","thread":main,"body":key}),
        )
    };
    let first = owed().unwrap();
    say("other-reply", "worker-b");
    assert!(owed().is_some());
    w.reject(
        "other-resolve",
        "worker-b",
        resolve(&first, "No reply needed"),
    );
    w.reject("empty-resolve", "worker-a", resolve(&first, " "));
    say("later-commander", "commander");
    w.reject(
        "stale-resolve",
        "worker-a",
        resolve(&first, "No reply needed"),
    );
    let second = owed().unwrap();
    assert_eq!(second["comment"], "later-commander");
    say("owner-reply", "worker-a");
    assert!(owed().is_none());
    let correct = |key: &str| {
        w.apply(
            key,
            "commander",
            json!({"operation":"amend","thread":main,"comment":"later-commander","body":key}),
        )
    };
    correct("correct-second");
    let corrected = owed().unwrap();
    assert_eq!(corrected["comment"], "later-commander");
    w.reject(
        "stale-version",
        "worker-a",
        resolve(&second, "No reply needed"),
    );
    w.apply(
        "resolve-corrected",
        "worker-a",
        resolve(&corrected, "Informational"),
    );
    assert!(owed().is_none());
    correct("correct-again");
    assert!(owed().is_some());
}

#[test]
fn finding_debts_seeks_its_rows_and_leaves_the_history_other_readers_loaded() {
    let w = Store::new();
    let thread = w.start(&EVERY);
    let owed = owed::all(&w.db).unwrap();
    let owed = owed.iter().map(|row| serde_json::to_value(row).unwrap());
    let owed: Vec<_> = owed.filter(|row| row["session"] == "worker-a").collect();
    let read = json!({"key":"read","actor":"worker-a","command":{"operation":"acknowledge","thread":thread,"comment":owed[0]["comment"],"digest":owed[0]["digest"]}});
    let db = &w.db;
    let insert = "INSERT INTO workspace_requests(key,request,receipt) VALUES ('read',?1,'{}')";
    db.execute(insert, [read.to_string()]).unwrap();
    let history = include_str!("../../main_history.sql");
    db.execute_batch(history).unwrap();
    for (session, peers) in [(Some("worker-a"), true), (Some("worker-b"), false)] {
        let plan = plan(db, owed::MESSAGES, params![session, peers, true]);
        let reads_all_comments = |line: &String| {
            line == "SCAN c"
                || line.starts_with("SCAN workspace_comments")
                || line.contains("AUTOMATIC")
        };
        assert!(!plan.iter().any(reads_all_comments), "{plan:?}");
        assert!(
            plan.iter()
                .any(|line| line.contains("workspace_commander_comments")),
            "{plan:?}"
        );
    }
    let (_, binds) = history.split_once("-- binds\n").unwrap();
    db.execute_batch(binds).unwrap();
    let events = "SELECT count(*) FROM main_events WHERE operation='acknowledge'";
    let kept: i64 = db.query_row(events, [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 1, "the acknowledgements are still there");
    let fills = history.split(';').filter_map(|part| {
        let start = part.find("INSERT INTO main_")?;
        Some(plan(db, &part[start..], []))
    });
    let fills: Vec<_> = fills.collect();
    assert_eq!(fills.len(), 2);
    for plan in fills {
        let indexed = |line: &String| line.contains("USING INDEX workspace_request_operation");
        let scans = |line: &String| line.starts_with("SCAN workspace_requests");
        assert!(
            plan.iter().any(indexed) && !plan.iter().any(scans),
            "{plan:?}"
        );
    }
}
