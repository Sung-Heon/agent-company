use super::{begin, show};
use crate::journal::outcomes::{GOAL_OUTCOMES_VERSION, query};

#[test]
fn a_transaction_that_records_nothing_leaves_the_store_unchanged_for_its_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite3");
    let mut db = crate::storage::database(&path).unwrap();
    begin(&mut db).unwrap().commit().unwrap();
    let reader = crate::storage::database(&path).unwrap();
    let version = || {
        reader
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    begin(&mut db).unwrap().commit().unwrap();
    assert_eq!(version(), before);
}

#[test]
fn a_store_from_each_recent_schema_reaches_the_same_tables_and_keeps_its_rows() {
    let schema = |db: &rusqlite::Connection| {
        db.prepare("SELECT type,name,sql FROM sqlite_master ORDER BY type,name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<(String, String, Option<String>)>>>()
            .unwrap()
    };
    let recent = [
        "mission_outcomes",
        "workspace_tailscale_plans",
        "workspace_report_gates",
    ];
    for (version, missing) in [
        (26, &recent[..]),
        (26, &recent[..2]),
        (27, &recent[..1]),
        (28, &recent[..1]),
        (29, &[][..]),
    ] {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        begin(&mut db).unwrap().commit().unwrap();
        let current = schema(&db);
        let gates = !missing.contains(&"workspace_report_gates");
        if gates {
            db.execute(
                "INSERT INTO workspace_report_gates VALUES ('r','pass','seen','then')",
                [],
            )
            .unwrap();
        }
        for table in missing {
            db.execute_batch(&format!("DROP TABLE {table}")).unwrap();
        }
        db.pragma_update(None, "user_version", version).unwrap();
        begin(&mut db).unwrap().commit().unwrap();
        assert_eq!(schema(&db), current, "from {version} without {missing:?}");
        let reached: u32 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(reached, super::SCHEMA_VERSION);
        let kept: i64 = db
            .query_row("SELECT count(*) FROM workspace_report_gates", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(kept, i64::from(gates));
    }
}

#[test]
fn only_a_store_from_before_outcomes_reads_as_having_none() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut db = crate::storage::database(&root.join("journal.sqlite3")).unwrap();
    begin(&mut db).unwrap().commit().unwrap();
    db.execute_batch(
        r#"INSERT INTO missions(id,document) VALUES ('m1','{"id":"m1","revisions":[]}')"#,
    )
    .unwrap();
    db.execute_batch("DROP TABLE mission_outcomes").unwrap();
    let refused = || show(root, None).err().unwrap().to_string();
    assert!(refused().contains("mission_outcomes"));
    db.pragma_update(None, "user_version", (GOAL_OUTCOMES_VERSION - 1) as i64)
        .unwrap();
    let journal = show(root, None).unwrap();
    assert_eq!((journal.missions.len(), journal.outcomes.len()), (1, 0));
    begin(&mut db).unwrap().commit().unwrap();
    db.execute_batch("ALTER TABLE mission_outcomes RENAME COLUMN work_key TO damaged")
        .unwrap();
    assert!(refused().contains("work_key"));
}

#[test]
fn two_processes_can_upgrade_the_same_store_at_once() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("journal.sqlite3");
    let open = || crate::storage::database(&path).unwrap();
    let mut db = open();
    begin(&mut db).unwrap().commit().unwrap();
    db.execute_batch(
        r#"INSERT INTO missions(id,document) VALUES ('m1','{"id":"m1","revisions":[]}');
           INSERT INTO tasks(id,mission,document) VALUES ('t1','m1','{"id":"t1","mission":"m1","revisions":[],"state":{"phase":"cancelled","revision":1,"generation":1},"current_sortie":null,"latest_report":null,"sorties":[],"reports":[],"assessments":[]}');
           DROP TABLE mission_outcomes;"#,
    )
    .unwrap();
    db.pragma_update(None, "user_version", (GOAL_OUTCOMES_VERSION - 1) as i64)
        .unwrap();
    let first = begin(&mut db).unwrap();
    std::thread::scope(|scope| {
        let second = scope.spawn(|| {
            let mut other = open();
            begin(&mut other)
                .map(|transaction| transaction.commit().unwrap())
                .map_err(|error| error.to_string())
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        first.commit().unwrap();
        assert_eq!(second.join().unwrap(), Ok(()));
    });
    assert_eq!(query(&open(), Some("m1")).unwrap().len(), 1);
}
