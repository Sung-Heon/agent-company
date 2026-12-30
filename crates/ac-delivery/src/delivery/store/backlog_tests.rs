use super::*;
use crate::delivery::store::tests::store;
const FULL_CHECK: Duration = Duration::from_secs(60);

fn request(db: &Connection, key: &str, operation: &str) {
    db.execute(
        "INSERT INTO workspace_requests(key,request,receipt)
         VALUES (?1,json_object('command',json_object('operation',?2)),'{}')",
        [key, operation],
    )
    .unwrap();
}

fn claim(db: &Connection, id: &str) {
    db.execute(
        "INSERT INTO workspace_deliveries(id,thread,session,generation,document,sent_at)
         VALUES (?1,'t','s',1,'{}','then')",
        [id],
    )
    .unwrap();
}

#[test]
fn an_observation_leaves_the_stamp_and_every_other_command_moves_it() {
    let (_root, db) = store();
    request(&db, "said", "comment");
    let before = stamp(&db, &Notices::NONE).unwrap();
    request(&db, "watched", "observe");
    assert_eq!(stamp(&db, &Notices::NONE).unwrap(), before);
    request(&db, "read", "acknowledge");
    assert_ne!(stamp(&db, &Notices::NONE).unwrap(), before);
}

#[test]
fn a_send_that_takes_a_withdrawn_sends_row_moves_the_stamp() {
    let (_root, db) = store();
    claim(&db, "a");
    let first = stamp(&db, &Notices::NONE).unwrap();
    db.execute("DELETE FROM workspace_deliveries WHERE id='a'", [])
        .unwrap();
    claim(&db, "b");
    assert_ne!(stamp(&db, &Notices::NONE).unwrap(), first);
    let unseen = stamp(&db, &Notices::NONE).unwrap();
    db.execute("UPDATE workspace_deliveries SET seen_at='now'", [])
        .unwrap();
    assert_ne!(stamp(&db, &Notices::NONE).unwrap(), unseen);
}

#[test]
fn a_reused_selection_rests_only_for_the_time_left_before_the_full_check() {
    let (root, _) = store();
    let db = crate::storage::read_database(&root.path().join("journal.sqlite3")).unwrap();
    let backlog = Backlog::new(Checks::NONE, FULL_CHECK);
    let read = || {
        backlog
            .read(&db, root.path(), "http://fixture")
            .unwrap()
            .recheck
    };
    let age = |seconds| {
        backlog.last.lock().unwrap().as_mut().unwrap().1 =
            Instant::now() - Duration::from_secs(seconds);
    };
    assert_eq!(read(), FULL_CHECK);
    age(59);
    let left = read();
    assert!(
        left <= Duration::from_secs(1) && !left.is_zero(),
        "{left:?}"
    );
    age(60);
    assert_eq!(read(), FULL_CHECK);
}

#[test]
fn backlog_skips_stamp_when_data_version_is_unchanged_and_invalidates_on_commit() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SOURCES_CALLS: AtomicUsize = AtomicUsize::new(0);
    fn count_sources(_: &Connection) -> Result<Vec<String>> {
        SOURCES_CALLS.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }

    SOURCES_CALLS.store(0, Ordering::SeqCst);
    let (root, writer) = store();
    let reader = crate::storage::read_database(&root.path().join("journal.sqlite3")).unwrap();
    let checks = Checks {
        notices: Notices {
            sources: count_sources,
            ..Notices::NONE
        },
        ..Checks::NONE
    };
    let backlog = Backlog::new(checks, FULL_CHECK);

    let _ = backlog
        .read(&reader, root.path(), "http://fixture")
        .unwrap();
    assert_eq!(SOURCES_CALLS.load(Ordering::SeqCst), 1);

    let _ = backlog
        .read(&reader, root.path(), "http://fixture")
        .unwrap();
    assert_eq!(SOURCES_CALLS.load(Ordering::SeqCst), 1);

    request(&writer, "comment-1", "comment");
    let _ = backlog
        .read(&reader, root.path(), "http://fixture")
        .unwrap();
    assert_eq!(SOURCES_CALLS.load(Ordering::SeqCst), 2);

    let _ = backlog
        .read(&reader, root.path(), "http://fixture")
        .unwrap();
    assert_eq!(SOURCES_CALLS.load(Ordering::SeqCst), 2);

    request(&writer, "observe-1", "observe");
    let _ = backlog
        .read(&reader, root.path(), "http://fixture")
        .unwrap();
    assert_eq!(SOURCES_CALLS.load(Ordering::SeqCst), 3);

    let _ = backlog
        .read(&reader, root.path(), "http://fixture")
        .unwrap();
    assert_eq!(SOURCES_CALLS.load(Ordering::SeqCst), 3);
}
