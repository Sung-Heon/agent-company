use super::{Result, manual, queue_blocked, serial, supervisor};
use crate::workspace::{
    board::{Landing, Queued},
    worker::usage::Installed,
};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashMap;

pub(in crate::workspace) fn standing(db: &Connection) -> Result<Landing> {
    let mut landing = Landing {
        enabled: false,
        reports: HashMap::new(),
        wait: manual::report_wait,
    };
    if !db.table_exists(None, "landing_progress")? || !db.table_exists(None, "landing_checks")? {
        return Ok(landing);
    }
    landing.enabled = serial::enabled();
    let mut rows = db.prepare(
        "SELECT r.value,p.status,c.snapshot FROM tasks t
         JOIN json_each(t.document,'$.reports') r
             ON json_extract(r.value,'$.id')=json_extract(t.document,'$.latest_report')
         LEFT JOIN landing_progress p ON p.task=t.id AND p.report=json_extract(r.value,'$.id')
         LEFT JOIN landing_checks c ON c.report=p.report
         WHERE json_extract(t.document,'$.state.phase')='reported'",
    )?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let report: Value = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        let status: Option<String> = row.get(1)?;
        let check: Value = row
            .get_ref(2)?
            .as_str_or_null()?
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        landing.reports.insert(
            report["id"].as_str().ok_or("Missing report")?.to_owned(),
            Queued {
                eligible: serial::eligible(db, &report)?,
                ended: !supervisor::pending(status.as_deref()),
                blocked: queue_blocked(&check),
                status,
                check,
            },
        );
    }
    Ok(landing)
}

pub(in crate::workspace) fn installs(db: &Connection) -> Result<Installed> {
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
