use super::{Result, block, manual, queue};
use crate::{
    board::{Landing, Queued},
    journal::{GateStatus, Journal, generated::Phase},
    worker::usage::Installed,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::HashMap;

pub fn standing(db: &Connection, journal: &Journal) -> Result<Landing> {
    let mut landing = Landing {
        enabled: false,
        reports: HashMap::new(),
        wait: manual::report_wait,
    };
    if !db.table_exists(None, "landing_progress")? || !db.table_exists(None, "landing_checks")? {
        return Ok(landing);
    }
    landing.enabled = queue::enabled();
    let mut saved = db.prepare(
        "SELECT p.status,c.snapshot FROM landing_progress p
         LEFT JOIN landing_checks c ON c.report=p.report WHERE p.task=?1 AND p.report=?2",
    )?;
    let reported = journal
        .tasks
        .iter()
        .filter(|task| task.state.phase == Phase::Reported);
    for task in reported {
        let latest = task.latest_report.as_ref();
        let Some(report) = task.reports.iter().find(|r| Some(&r.id) == latest) else {
            continue;
        };
        let row: Option<(String, Option<String>)> = saved
            .query_row([&task.id, &report.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let (status, check) = row.unzip();
        let check: Value = check
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let gate = report.gate.as_ref().map(|gate| gate.status);
        let queued = Queued {
            eligible: queue::enters(
                gate == Some(GateStatus::Pass),
                &queue::mode(&report.evidence),
            ),
            ended: !queue::pending(status.as_deref()),
            blocked: block::parked(&check),
            status,
            check,
        };
        landing.reports.insert(report.id.clone(), queued);
    }
    Ok(landing)
}

pub fn installs(db: &Connection) -> Result<Installed> {
    let has_queue: bool = db.query_row(
        "SELECT count(*)=2 FROM pragma_table_info('landing_progress')
        WHERE name IN ('review_commit','review_receipt')",
        [],
        |r| r.get(0),
    )?;
    let mut installs = HashMap::new();
    if has_queue {
        let mut stmt = db.prepare("SELECT task,report,review_commit,review_receipt FROM landing_progress WHERE status='done'")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let key = (r.get::<_, String>(0)?, r.get::<_, String>(1)?);
            let head = r.get::<_, Option<String>>(2)?.unwrap_or_default();
            let receipt = r.get::<_, Option<String>>(3)?.unwrap_or_default();
            let reviewed = serde_json::from_str::<Value>(&receipt)
                .ok()
                .is_some_and(|v| {
                    ["reference", "observation"]
                        .iter()
                        .all(|k| v[k].as_str().is_some_and(|s| !s.trim().is_empty()))
                });
            installs.insert(key, (head, reviewed));
        }
    }
    Ok(installs)
}

#[test]
fn only_a_finished_landing_with_a_whole_receipt_counts_as_reviewed() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch("CREATE TABLE landing_progress(task,report,status)")?;
    assert!(installs(&db)?.is_empty());
    let receipt = r#"{"reference":"review","observation":"ok"}"#;
    db.execute_batch(&format!(
        "ALTER TABLE landing_progress ADD COLUMN review_commit;
         ALTER TABLE landing_progress ADD COLUMN review_receipt;
         INSERT INTO landing_progress VALUES('a','r','done','c1','{receipt}'),('b','r','done','c2','{{}}'),
             ('c','r','active','c3','{receipt}');"
    ))?;
    let mut read: Vec<_> = installs(&db)?.into_iter().collect();
    read.sort();
    let row = |task: &str, commit: &str, reviewed| {
        (
            (task.to_owned(), "r".to_owned()),
            (commit.to_owned(), reviewed),
        )
    };
    assert_eq!(read, [row("a", "c1", true), row("b", "c2", false)]);
    Ok(())
}

#[test]
fn standing_judges_the_latest_report_by_the_gate_and_request_its_journal_already_holds() {
    let board = super::tests::Board::new(&["passed", "unchecked", "unasked"]);
    let db = &board.db;
    db.execute_batch(
        "CREATE TABLE landing_progress(task TEXT PRIMARY KEY, report TEXT NOT NULL, status TEXT NOT NULL);
         CREATE TABLE landing_checks(report TEXT PRIMARY KEY, snapshot TEXT NOT NULL);",
    )
    .unwrap();
    for task in ["passed", "unchecked", "unasked"] {
        let asked = if task == "unasked" {
            "other"
        } else {
            "ac:queue"
        };
        let report = |id: String| {
            serde_json::json!({"id":id,"sortie":"take","actor":"worker","outcome":"delivered","summary":"Done","recorded_at":"2026-12-19T00:00:00Z",
                "basis":{"mission_revision":1,"revision":1,"generation":0},"evidence":[{"reference":asked,"observation":"routine"}]})
        };
        let reports = serde_json::json!([report(format!("{task}-old")), report(task.into())]);
        db.execute(
            "UPDATE tasks SET document=json_set(document,'$.state.phase','reported','$.latest_report',id,'$.reports',json(?2)) WHERE id=?1",
            [task, &reports.to_string()],
        )
        .unwrap();
        if task != "unchecked" {
            db.execute("INSERT INTO workspace_report_gates(report,status,observation,recorded_at) VALUES(?1,'pass','','')", [task])
                .unwrap();
        }
    }
    let journal = crate::board::history::journal(db, board.root()).unwrap();
    let landing = standing(db, &journal).unwrap();
    assert!(!landing.enabled);
    let mut read: Vec<_> = landing
        .reports
        .iter()
        .map(|(id, q)| (&**id, q.eligible))
        .collect();
    read.sort_unstable();
    assert_eq!(
        read,
        [("passed", true), ("unasked", false), ("unchecked", false)]
    );
}
