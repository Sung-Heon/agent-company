use super::*;
use crate::landing::tests::Board;
use serde_json::json;

#[test]
fn a_stored_failed_gate_gets_one_retry_per_task_and_commit() {
    let board = Board::new(&["ws-open-task"]);
    board.register("main");
    let db = &board.db;
    db.execute_batch(
        "CREATE TABLE landing_gate_retry(task TEXT NOT NULL, commit_oid TEXT NOT NULL, attempts INTEGER NOT NULL, PRIMARY KEY(task,commit_oid)) STRICT;",
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO workspace_report_gates VALUES('r1','fail','cargo xtask verify failed under load','2026-12-19');
         INSERT INTO workspace_report_gates VALUES('r2','fail','cargo xtask verify failed under load','2026-12-19');
         INSERT INTO workspace_report_gates VALUES('unrun','not_run','Verification skipped','2026-12-19');
         INSERT INTO workspace_report_gates VALUES('r3','fail','cargo xtask verify failed under load','2026-12-19');",
    )
    .unwrap();
    let item = json!({"evidence":[{"reference":"ac:queue","observation":"routine"}]});
    let first = "1".repeat(40);
    let second = "2".repeat(40);
    let retry = |report: &str, commit: &str, item: &Value| {
        let work = Work {
            task: "ws-open-task".into(),
            report: report.into(),
            commit: commit.into(),
        };
        request_gate_retry(db, board.app(), "main", &work, item).unwrap()
    };
    assert!(!retry("unrun", &first, &item));
    assert!(!retry("missing", &first, &item));
    assert!(retry("r1", &first, &item));
    assert!(
        !retry("r1", &first, &item),
        "same report replays without a second comment"
    );
    assert!(!retry("r2", &first, &item), "same commit is capped");
    assert!(retry("r2", &second, &item), "new commit resets the cap");
    assert!(!retry("r3", &second, &item), "a later report is capped too");
    let third = "3".repeat(40);
    assert!(
        !retry("r3", &third, &json!({"evidence":[]})),
        "manual report has no queue mode"
    );
    assert!(
        retry("r3", &third, &item),
        "the same report retries once it is a queue report"
    );
    let comments: i64 = db
        .query_row(
            "SELECT count(*) FROM workspace_comments WHERE thread='ws-open-task' AND id LIKE 'repair-%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(comments, 3);
    let spent: i64 = db
        .query_row(
            "SELECT count(*) FROM workspace_comments WHERE thread='ws-open-task' AND id LIKE 'landing-limit-%' AND body LIKE '%다시 실패했습니다%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 2, "each capped report says so");
}

#[test]
fn one_remote_main_observation_judges_every_block_base_and_its_failure_keeps_host_text_private() {
    let main: Result<String> = Ok("b".repeat(40));
    let stale = json!({"review":"blocker","base":"a".repeat(40)});
    let current = json!({"review":"blocker","base":"b".repeat(40)});
    assert_eq!(
        arrival_block_reason(&main, &stale).as_deref(),
        Some("main moved")
    );
    assert_eq!(arrival_block_reason(&main, &current), None);
    assert_eq!(
        arrival_block_reason(&main, &json!({"review":"blocker"})).as_deref(),
        Some("Block lacks its base")
    );
    let token = "ghp_ArrivalReasonSecret0123456789abcdefAB";
    let dir = tempfile::Builder::new().prefix(token).tempdir().unwrap();
    let logs = dir.path().join("logs");
    let args = ["rev-parse", "--verify", "refs/remotes/origin/main"];
    let main: Result<String> =
        crate::slots::git::git_logged(&logs, &dir.path().join("gone"), &args)
            .map(|out| String::from_utf8_lossy(&out).trim().to_owned());
    let reason = arrival_block_reason(&main, &current).unwrap();
    assert!(!reason.contains(token) && !reason.contains("/"), "{reason}");
    assert!(reason.starts_with("git rev-parse failed, a file or directory was missing, exit 128; raw output stays on this host as host-output-"), "{reason}");
}
