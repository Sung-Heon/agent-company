use crate::workspace::{Result, lifecycle, uncertain};
use axum::{Json, http::StatusCode};
use rusqlite::Connection;
use serde_json::{Value, json};

#[derive(Clone)]
pub(super) struct Actor(pub(super) String);
pub(super) type Failure = (StatusCode, Json<Value>);
pub(super) type ApiResult = std::result::Result<Json<Value>, Failure>;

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
