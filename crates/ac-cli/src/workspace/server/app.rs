use super::{share::Share, views::Views};
use crate::{
    storage,
    workspace::{
        Result,
        delivery::{self, Checks, Mark},
        landing, lifecycle,
        push::direct::Direct,
        uncertain,
        worker::machines::retire,
    },
};
use axum::{Json, http::StatusCode};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, atomic::AtomicU64},
    time::SystemTime,
};

pub(super) struct App {
    pub(super) root: PathBuf,
    pub(super) monitor: Mutex<Connection>,
    pub(super) empty: Mutex<Option<(i64, String, String, bool)>>,
    pub(super) origin: String,
    pub(super) commander_login: Option<String>,
    pub(super) proxy_uid: u32,
    pub(super) address: SocketAddr,
    pub(super) overlord: Option<(String, String)>,
    pub(super) host: OnceLock<String>,
    pub(super) started: SystemTime,
    pub(super) push_lock: Arc<Mutex<()>>,
    pub(super) push_generation: AtomicU64,
    pub(super) direct: Mutex<Option<Arc<Direct>>>,
    pub(super) share: Share,
    pub(super) views: Views,
}

pub(super) const CHECKS: Checks = Checks {
    notices: landing::notice::notices(),
    retired: retire::silent,
};

#[derive(Clone)]
pub(super) struct Actor(pub(super) String);
pub(super) type Failure = (StatusCode, Json<Value>);
pub(super) type ApiResult = std::result::Result<Json<Value>, Failure>;

pub(super) fn monitor(root: &Path) -> Result<Mutex<Connection>> {
    let monitor = storage::database(&root.join("journal.sqlite3"))?;
    let mode: String = monitor.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    if mode != "wal" {
        return Err("Workspace requires SQLite write-ahead logging on a local filesystem".into());
    }
    monitor.execute_batch("PRAGMA query_only=ON")?;
    Ok(Mutex::new(monitor))
}

pub(super) fn endpoint(address: SocketAddr) -> String {
    format!("http://{address}/agent-company")
}

impl App {
    pub(super) fn overlord(&self) -> Option<&str> {
        self.overlord.as_ref().map(|(base, _)| base.as_str())
    }

    pub(super) fn mark(&self, scope: Mark) -> Result<()> {
        let (root, endpoint) = (&self.root, endpoint(self.address));
        let db = storage::read_database(&root.join("journal.sqlite3"))?;
        let (_, marked) = delivery::mark(&db, root, &endpoint, scope, &CHECKS.notices)?;
        if lifecycle::main_session(&db)?.is_some() && !marked {
            return Err("The main session's hook marker could not be written".into());
        }
        Ok(())
    }

    pub(super) fn committed(&self, receipt: Value) -> Result<Value> {
        self.mark(Mark::Refresh).map_err(|e| uncertain::ReceiptUncertain(
            format!("Request committed but hook marker refresh failed ({e}); retry the identical request.")))?;
        Ok(receipt)
    }

    // data_version is comparable only on the same connection. Never write
    // through this handle or keep a transaction open across observations.
    pub(super) fn revision(&self) -> Option<i64> {
        self.monitor
            .lock()
            .ok()?
            .query_row("PRAGMA data_version", [], |r| r.get(0))
            .ok()
    }
    pub(super) fn replies(
        &self,
        actor: String,
        provider: String,
        peer_replies: bool,
    ) -> Result<Value> {
        // Sample before the read. A concurrent commit can cause a miss,
        // never stamp a previous empty list with a newer version.
        let key = self
            .revision()
            .map(|v| (v, actor.clone(), provider.clone(), peer_replies));
        if let Some(k) = &key
            && self
                .empty
                .lock()
                .is_ok_and(|saved| saved.as_ref() == Some(k))
        {
            return Ok(json!({"owed":[]}));
        }
        let answer = delivery::replies(&self.root, &actor, &provider, peer_replies)?;
        if answer["owed"].as_array().is_some_and(Vec::is_empty)
            && let Ok(mut saved) = self.empty.lock()
        {
            *saved = key;
        }
        Ok(answer)
    }
}

pub(super) fn refused(status: StatusCode, text: &str) -> Failure {
    (status, Json(json!({"error": text})))
}

pub(super) fn broken(error: impl std::fmt::Display) -> Failure {
    refused(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
}

pub(super) fn failed(error: Box<dyn std::error::Error>) -> Failure {
    let busy = matches!(
        error
            .downcast_ref::<rusqlite::Error>()
            .and_then(rusqlite::Error::sqlite_error_code),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    );
    let status = if busy || error.is::<uncertain::ReceiptUncertain>() {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::CONFLICT
    };
    refused(status, &error.to_string())
}

pub(super) fn commander(actor: &Actor, refusal: &str) -> std::result::Result<(), Failure> {
    match actor.0 == "commander" {
        true => Ok(()),
        false => Err(refused(StatusCode::FORBIDDEN, refusal)),
    }
}

pub(super) fn leads(db: &Connection, actor: &str) -> Result<bool> {
    Ok(actor == "commander" || lifecycle::main_session(db)?.as_deref() == Some(actor))
}

pub(super) async fn blocking_value<T: Send + 'static>(
    action: impl FnOnce() -> Result<T> + Send + 'static,
) -> std::result::Result<T, Failure> {
    tokio::task::spawn_blocking(move || action().map_err(failed))
        .await
        .map_err(broken)?
}

pub(super) async fn blocking(action: impl FnOnce() -> Result<Value> + Send + 'static) -> ApiResult {
    blocking_value(move || action().map(Json)).await
}

#[test]
fn a_busy_store_or_an_uncertain_receipt_may_be_asked_again_and_a_refusal_may_not() {
    let sqlite = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
    let uncertain = uncertain::ReceiptUncertain("unknown".into());
    let errors: [(Box<dyn std::error::Error>, StatusCode); 5] = [
        (
            sqlite(rusqlite::ffi::SQLITE_BUSY).into(),
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            sqlite(rusqlite::ffi::SQLITE_LOCKED).into(),
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (uncertain.into(), StatusCode::SERVICE_UNAVAILABLE),
        (
            sqlite(rusqlite::ffi::SQLITE_CORRUPT).into(),
            StatusCode::CONFLICT,
        ),
        ("refused".into(), StatusCode::CONFLICT),
    ];
    for (error, status) in errors {
        assert_eq!(failed(error).0, status);
    }
}
