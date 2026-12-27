use super::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::de::DeserializeOwned;

pub fn now(db: &Connection) -> Result<String> {
    let now = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')";
    Ok(db.query_row(now, [], |row| row.get(0))?)
}

pub fn load<T: DeserializeOwned>(db: &Connection, sql: &str, id: &str) -> Result<T> {
    let value: Option<String> = db
        .prepare_cached(sql)?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(serde_json::from_str(
        &value.ok_or_else(|| format!("No journal object {id}"))?,
    )?)
}

pub fn query<T: DeserializeOwned>(
    db: &Connection,
    sql: &str,
    parameters: impl rusqlite::Params,
) -> Result<Vec<T>> {
    db.prepare_cached(sql)?
        .query_map(parameters, |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}
