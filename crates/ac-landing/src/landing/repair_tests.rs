use super::*;
use crate::landing::{step, tests::Board};
use serde_json::json;

#[test]
fn a_ci_repair_says_what_became_of_the_same_tree_rerun() {
    let work = Work {
        task: "t".into(),
        report: "r".into(),
        commit: "c".into(),
    };
    let body = |rerun: Option<&str>| {
        let mut observed = json!({"ci":"failure","run_id":"9","failed_jobs":["rust"]});
        if let Some(rerun) = rerun {
            observed["rerun"] = json!(rerun);
        }
        retry_body(&work, &observed, 0, 0)
    };
    assert!(body(Some("9:1")).contains("같은 트리에서 한 번 재실행했지만 다시 실패했습니다"));
    assert!(body(Some("failed")).contains("재실행을 요청하지 못했습니다"));
    assert!(body(Some("unavailable")).contains("실행 식별자가 없어"));
    assert!(body(Some("expired")).contains("30분 안에 새 실행이 보이지 않았습니다"));
    assert!(body(None).contains("재실행하지 않았습니다"));
    assert!(body(Some("9:1")).contains("시험 실패: rust"));
}

const TASK: &str = "ws-open-task";

fn landed(tables: &str) -> (Board, Work) {
    let board = Board::new(&[TASK]);
    for session in ["main", "successor"] {
        board.register(session);
    }
    board.main("main");
    board
        .db
        .execute_batch(
            "CREATE TABLE landing_progress(task TEXT PRIMARY KEY, report TEXT NOT NULL, status TEXT NOT NULL, review_commit TEXT, review_receipt TEXT) STRICT;",
        )
        .unwrap();
    board.db.execute_batch(tables).unwrap();
    let work = Work {
        task: TASK.into(),
        report: "r".into(),
        commit: "c".into(),
    };
    (board, work)
}

fn said(board: &Board) -> Vec<(String, String)> {
    let sql = "SELECT id,body FROM workspace_comments WHERE id LIKE 'repair-%' OR id LIKE 'landing-limit-%'";
    let mut rows = board.db.prepare(sql).unwrap();
    let rows = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    rows.map(|row| row.unwrap()).collect()
}

#[test]
fn a_spent_conflict_bound_is_said_once_and_starts_no_worker() {
    let (board, work) = landed(
        "CREATE TABLE landing_conflict_rounds(task TEXT PRIMARY KEY, rounds INTEGER NOT NULL) STRICT;
         CREATE TABLE landing_review_rounds(task TEXT PRIMARY KEY, rounds INTEGER NOT NULL) STRICT;
         INSERT INTO landing_conflict_rounds VALUES('ws-open-task', 3);",
    );
    let conflict = json!({"conflict":true});
    step::retry(&board.db, board.app(), "main", &work, &conflict).unwrap();
    limit_comment(&board.db, board.app(), "successor", &work, "again".into()).unwrap();
    let [(id, body)] = said(&board).try_into().unwrap();
    assert_eq!(id, limit_key(TASK, "r"));
    assert!(
        body.contains("자동 충돌 재개 한도(3회)를 이미 썼습니다"),
        "{body}"
    );
}

#[test]
fn legacy_retry_without_a_request_says_so_once_and_names_available_evidence() {
    for review in [false, true] {
        let (board, work) = landed(
            "INSERT INTO landing_progress(task,report,status) VALUES('ws-open-task','r','retry');",
        );
        let observed = json!({"review":"blocker","review_detail":"historical blocker"});
        if review {
            review_comment(&board.db, board.app(), "main", &work, &observed).unwrap();
        }
        let stale = Work {
            report: "r-other".into(),
            ..work.clone()
        };
        review_comment(&board.db, board.app(), "main", &stale, &observed).unwrap();
        for _ in 0..2 {
            let status = progress(&board.db, board.app(), "main", &work).unwrap();
            assert_eq!(status.as_deref(), Some("retry"));
        }
        let [(id, body)] = said(&board).try_into().unwrap();
        assert_eq!(id, limit_key(TASK, "r"));
        assert!(body.contains("이전 커밋: c"), "{body}");
        assert_eq!(body.contains("landing-review-"), review, "{body}");
    }
}

#[test]
fn a_repeated_repair_request_is_recorded_once_and_a_different_one_is_refused() {
    let (board, work) = landed("");
    let ask = |body: &str| comment(&board.db, board.app(), "main", &work, body.into());
    ask("repair").unwrap();
    ask("repair").unwrap();
    assert!(ask("another").is_err());
    let [(id, body)] = said(&board).try_into().unwrap();
    assert_eq!((id, body.as_str()), (repair_key(TASK, "r"), "repair"));
}
