use super::{super::conditional_snapshot, *};

fn store_in_child_environment() -> Result<Option<tempfile::TempDir>> {
    let root = tempfile::tempdir()?;
    if std::env::var_os("AC_SNAPSHOT_FIXTURE").is_none() {
        let test = std::thread::current();
        let child = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", test.name().unwrap(), "--nocapture"])
            .env("AC_SNAPSHOT_FIXTURE", "1")
            .env("AC_REPOSITORIES", root.path().join("repositories.json"))
            .env("AC_SLOTS", root.path().join("slots"))
            .output()?;
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{child:?}"
        );
        return Ok(None);
    }
    super::super::initialize(root.path())?;
    Ok(Some(root))
}

#[test]
fn only_the_commander_gets_terminal_words_and_a_board_gets_them_in_recent_alone() -> Result<()> {
    let Some(root) = store_in_child_environment()? else {
        return Ok(());
    };
    let terminal = |viewer: &'static str, scope, opening| -> Result<bool> {
        let selection = Selection {
            session: None,
            viewer: Some(viewer),
            task: None,
            kind: SnapshotKind::Full,
            screen: Some(Screen {
                selected: None,
                after: None,
                amended_after: None,
                scope,
                opening,
            }),
            detail: false,
        };
        let view = snapshot(root.path(), selection, &mut |_| {})?;
        assert!(view.history.unwrap().terminal.is_none());
        Ok(view.recent.is_some())
    };
    assert!(terminal("commander", None, false)?);
    assert!(terminal("commander", Some("other"), false)?);
    assert!(!terminal("commander", Some("other"), true)?);
    assert!(terminal("worker-a", None, false)?);
    Ok(())
}

#[test]
fn a_writer_between_tag_and_body_does_not_mix_journal_versions() -> Result<()> {
    let Some(root) = store_in_child_environment()? else {
        return Ok(());
    };
    let db = storage::database(&root.path().join("journal.sqlite3"))?;
    db.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
    let selection = |task| Selection {
        session: None,
        viewer: Some("commander"),
        task,
        kind: SnapshotKind::Full,
        screen: None,
        detail: task.is_none(),
    };
    let revision = || db.query_row("PRAGMA data_version", [], |row| row.get(0));
    let writer = storage::database(&root.path().join("journal.sqlite3"))?;
    let (old_tag, old) = conditional_snapshot(
        root.path(),
        selection(None),
        "board",
        Some(revision()?),
        |_| {
            writer
                .execute(
                    "UPDATE workspace_settings SET value=91 WHERE key='max_open_goals'",
                    [],
                )
                .unwrap();
            false
        },
    )?;
    assert_ne!(old.unwrap().wip.max_open_goals, 91);
    let (tag, fresh) = conditional_snapshot(
        root.path(),
        selection(None),
        "board",
        Some(revision()?),
        |tag| tag == old_tag,
    )?;
    assert_ne!(tag, old_tag);
    assert_eq!(fresh.unwrap().wip.max_open_goals, 91);
    let (_, hit) = conditional_snapshot(
        root.path(),
        selection(Some("absent")),
        "board",
        Some(revision()?),
        |candidate| candidate == tag,
    )?;
    assert!(hit.is_none());
    Ok(())
}

#[test]
fn a_reading_changes_the_tag_only_when_its_time_runs_out() -> Result<()> {
    let Some(root) = store_in_child_environment()? else {
        return Ok(());
    };
    let db = storage::database(&root.path().join("journal.sqlite3"))?;
    db.execute_batch("PRAGMA foreign_keys=OFF")?;
    let read = || -> Result<(String, bool)> {
        let selection = Selection {
            session: None,
            viewer: Some("commander"),
            task: None,
            kind: SnapshotKind::Full,
            screen: None,
            detail: false,
        };
        let (tag, view) = conditional_snapshot(root.path(), selection, "", Some(1), |_| false)?;
        Ok((tag, view.unwrap().conditions[0].stale))
    };
    let fresh = loop {
        db.execute(
            "REPLACE INTO workspace_readings(source,subject,level,summary,since,observed_at,valid_seconds) VALUES ('worker','build','ok','','2026-01-01T00:00:00.000Z',strftime('%Y-%m-%dT%H:%M:%fZ','now'),1)",
            [],
        )?;
        let (tag, stale) = read()?;
        if !stale {
            break tag;
        }
    };
    loop {
        let (tag, stale) = read()?;
        assert_eq!(tag != fresh, stale);
        if stale {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
