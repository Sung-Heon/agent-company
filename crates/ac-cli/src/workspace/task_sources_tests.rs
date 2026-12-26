use super::*;

/// The reader's limit at 4096 bytes, which a registered ID can reach but which would cost one more
/// workspace to show, the refusal of an empty ID or a negative cursor, which no registration or
/// store yields, and a store that vanishes between the nearest-input read and the count.
#[test]
fn the_reader_limit_and_a_vanished_store_hold_without_a_workspace() {
    assert!(reader_arguments(&"x".repeat(ARGUMENT_BYTES), 0).is_some());
    assert_eq!(reader_arguments(&"x".repeat(ARGUMENT_BYTES + 1), 0), None);
    assert_eq!(reader_arguments("", 7), None);
    assert_eq!(reader_arguments("p", -1), None);
    let dir = tempfile::tempdir().unwrap();
    let gone = terminal_after(&dir.path().join("absent.sqlite3"), "prov-1", 20, 0);
    assert_eq!(gone["state"], "unknown");
}

#[test]
fn task_unix_prefers_work_then_journal() {
    let v = json!({
        "threads": [{"id": "t1", "session": "main", "target": {"kind": "task", "id": "task-1"}}],
        "sessions": [{"id": "main", "provider_session": "prov-1"}],
        "work_sources": [],
        "interpretations": [{"kind": "work", "object": "task-1", "thread": "t9", "actor": "main", "recorded_at": "2026-12-11T00:22:39.783Z"}],
        "journal": {"tasks": [{"id": "task-1", "revisions": [{"recorded_at": "2026-12-10T21:11:06.774Z"}]}]},
        "comments": [],
    });
    assert_eq!(task_unix(&v, "task-1"), Some(1796948559));
    let open = json!({
        "threads": [{"id": "t1", "session": "main", "target": {"kind": "task", "id": "task-1"}}],
        "sessions": [{"id": "main", "provider_session": "prov-1"}],
        "work_sources": [],
        "interpretations": [],
        "journal": {"tasks": [{"id": "task-1", "revisions": [{"recorded_at": "2026-12-10T21:11:06.774Z"}]}]},
        "comments": [],
    });
    assert_eq!(task_unix(&open, "task-1"), Some(1796937066));
}
