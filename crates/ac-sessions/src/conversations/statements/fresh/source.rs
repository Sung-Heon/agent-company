use crate::conversations::import;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SourceState {
    pub agent: String,
    pub log: String,
    pub import: &'static str,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileStamp {
    pub len: u64,
    pub modified: SystemTime,
}

pub(super) struct ArchivedHead {
    pub session: String,
    pub digest: String,
    pub agent: Option<String>,
    pub source_bytes: u64,
    pub consumed_bytes: u64,
}

pub(super) struct Verified {
    pub path: PathBuf,
    pub canon: String,
    pub agent: String,
    pub stamp: FileStamp,
    pub digest: String,
}

fn source_stamp(path: &Path) -> Result<FileStamp, String> {
    let meta = fs::metadata(path).map_err(|e| format!("recorded source is unavailable ({e})"))?;
    if !meta.is_file() {
        return Err("recorded source is not a regular file".into());
    }
    let modified = meta
        .modified()
        .map_err(|e| format!("recorded source modification time is unavailable ({e})"))?;
    Ok(FileStamp {
        len: meta.len(),
        modified,
    })
}

fn archive_head(root: &Path, canon: &str) -> Result<Option<ArchivedHead>, String> {
    let db_path = root.join("conversations.sqlite3");
    if !db_path.exists() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("archive could not be read ({e})"))?;
    db.busy_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    let head = db
        .query_row(
            "SELECT s.session_id, s.digest, s.agent, s.source_bytes, s.consumed_bytes
             FROM source_heads h JOIN snapshots s ON s.digest = h.snapshot WHERE h.path = ?1",
            [canon],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| format!("archive source heads could not be read ({e})"))?;
    let Some((session, digest, agent, source_bytes, consumed_bytes)) = head else {
        return Ok(None);
    };
    Ok(Some(ArchivedHead {
        session,
        digest,
        agent,
        source_bytes: u64::try_from(source_bytes).map_err(|e| e.to_string())?,
        consumed_bytes: u64::try_from(consumed_bytes).map_err(|e| e.to_string())?,
    }))
}

fn heads(head: &ArchivedHead, session: &str, source: &Verified) -> bool {
    head.session == session
        && head.digest == source.digest
        && head.agent.as_deref() == Some(source.agent.as_str())
        && head.source_bytes == source.stamp.len
        && head.consumed_bytes == source.stamp.len
}

fn import_whole(
    root: &Path,
    agent: &str,
    log: &str,
    session: &str,
) -> Result<(&'static str, Verified), String> {
    let path = PathBuf::from(log);
    let before = source_stamp(&path)?;
    let receipts =
        import(agent, root, std::slice::from_ref(&path)).map_err(|error| error.to_string())?;
    let receipt = receipts.last().ok_or("import produced no receipt")?;
    let stamp = source_stamp(&path)?;
    if receipt.session != session {
        return Err("recorded source log holds a different session".into());
    }
    if before != stamp {
        return Err("recorded source changed during import".into());
    }
    if receipt.deferred_bytes > 0 {
        return Err(format!(
            "recorded source has {} deferred bytes after its last complete record",
            receipt.deferred_bytes
        ));
    }
    let canon = fs::canonicalize(&path)
        .map_err(|error| format!("recorded source path could not be resolved ({error})"))?
        .to_str()
        .ok_or("recorded source path is not UTF-8")?
        .to_owned();
    let head =
        archive_head(root, &canon)?.ok_or("archive has no source head for the recorded source")?;
    let source = Verified {
        path,
        canon,
        agent: agent.to_owned(),
        stamp,
        digest: receipt.snapshot.clone(),
    };
    if !heads(&head, session, &source) {
        return Err("archive source head did not match the imported complete snapshot".into());
    }
    let known = receipt.stored == "known";
    Ok((if known { "current" } else { "imported" }, source))
}

pub(super) fn catch_up(
    root: &Path,
    agent: &str,
    log: &str,
    session: &str,
) -> (SourceState, Option<Verified>) {
    let (import, error, verified) = match import_whole(root, agent, log, session) {
        Ok((import, source)) => (import, None, Some(source)),
        Err(error) => ("failed", Some(error), None),
    };
    let state = SourceState {
        agent: agent.to_owned(),
        log: log.to_owned(),
        import,
        error,
    };
    (state, verified)
}

pub(super) fn still_current(root: &Path, session: &str, source: &Verified) -> Result<(), String> {
    if source_stamp(&source.path)? != source.stamp {
        return Err(format!(
            "source {} changed during the read; freshness is unknown",
            source.path.display()
        ));
    }
    if !archive_head(root, &source.canon)?.is_some_and(|head| heads(&head, session, source)) {
        return Err(format!(
            "archive source head changed during the read for {}",
            source.path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
