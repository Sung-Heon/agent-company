use super::{Observation, Selection, SnapshotKind, View, project};
use crate::storage;
use crate::workspace::{Result, promises, schedule, session_list::schema, terminal, worker};
use rusqlite::Connection;
use std::{fs, path::Path};

fn tag(
    tx: &Connection,
    root: &Path,
    view: &str,
    revision: Option<i64>,
    observed: &Observation,
    selection: &Selection<'_>,
) -> Result<String> {
    let conditions = serde_json::to_string(&observed.conditions)?;
    let count = serde_json::to_string(&observed.occurrences)?;
    let overdue = promises::overdue_tag(tx)?;
    let late = schedule::goal_check::reading_tag(tx)?;
    let perf = serde_json::to_string(&observed.performance)?;
    let machines = worker::machines::tag(root);
    let archive = (selection.kind != SnapshotKind::Look).then(|| terminal::stamps(root));
    let devices = &observed.devices;
    let catalogs = observed.repositories.catalog_stamp();
    let files: Vec<_> = tx
        .prepare("SELECT json_extract(document,'$.path') FROM workspace_publications")?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|path| {
            Ok(fs::symlink_metadata(root.join(path?))
                .map(|file| (file.len(), file.modified().ok()))
                .ok())
        })
        .collect::<Result<_>>()?;
    // Schedules and their samples change only with this journal revision.
    let revision = revision.map_or_else(
        || format!("{:?}", std::time::SystemTime::now()),
        |revision| revision.to_string(),
    );
    Ok(storage::digest(
        format!("{view}{revision}{conditions}{count}{overdue}{late}{perf}{machines}{archive:?}{devices:?}{catalogs:?}{files:?}")
            .as_bytes(),
    ))
}

pub(in crate::workspace) fn conditional_snapshot(
    root: &Path,
    selection: Selection<'_>,
    view: &str,
    revision: Option<i64>,
    matches: impl FnOnce(&str) -> bool,
) -> Result<(String, Option<View>)> {
    let path = root.join("journal.sqlite3");
    let paged = selection.kind == SnapshotKind::First || selection.screen.is_some();
    let (db, beside) = match paged && selection.session.is_none() {
        true => storage::read_pair(&path)?,
        false => {
            let db = storage::read_database(&path)?;
            db.execute_batch("BEGIN")?;
            (db, None)
        }
    };
    schema(&db)?;
    let observed = Observation::read(&db, root)?;
    let tag = format!(
        "\"{}\"",
        tag(&db, root, view, revision, &observed, &selection)?
    );
    if matches(&tag) {
        return Ok((tag, None));
    }
    let made = project(&db, root, (selection, beside), observed, &mut |_| {})?;
    Ok((tag, Some(made)))
}
