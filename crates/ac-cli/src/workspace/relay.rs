use super::Result;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value, json};

pub(super) const STATEMENT: &[&str] = &["conversation", "event", "revision", "text", "role"];
pub(super) const GOAL: &[&str] = &["key", "title", "intent"];
pub(super) const LABEL: &str = "Unverified user quote relayed by a session";

pub(super) fn statement_id(args: &Value) -> Value {
    json!([args["conversation"], args["event"], args["revision"]])
}

pub(super) fn request_key(thread: &str, tool: &str, identity: Value) -> Result<String> {
    let digest = crate::storage::digest(&serde_json::to_vec(&json!([thread, tool, identity]))?);
    Ok(format!("mcp-{digest}"))
}

pub(super) const GOAL_LABEL: &str = "Session goal proposal";

pub(super) fn goal_proposal(thread: &str, key: &str, body: &str) -> Option<Value> {
    let (label, raw) = body.split_once('\n')?;
    if label != GOAL_LABEL || !key.starts_with("mcp-") {
        return None;
    }
    let args: Value = serde_json::from_str(raw).ok()?;
    (valid(GOAL, &args) && request_key(thread, "propose_goal", args["key"].clone()).ok()? == key)
        .then(|| json!({"title":args["title"],"intent":args["intent"]}))
}

pub(super) fn metadata(header: &str) -> Option<Value> {
    let (label, json) = header.split_once('\n')?;
    if label != LABEL {
        return None;
    }
    serde_json::from_str(json).ok()
}

pub(super) fn read(thread: &str, key: &str, body: &str) -> Option<Value> {
    let (header, text) = body.split_once("\n\n")?;
    let mut args = metadata(header)?;
    args.as_object_mut()?.insert("text".into(), json!(text));
    (valid(STATEMENT, &args)
        && args["role"] == "user"
        && request_key(thread, "record_statement", statement_id(&args)).ok()? == key)
        .then_some(args)
}

pub(super) fn same_event(a: &Value, b: &Value) -> bool {
    a["conversation"] == b["conversation"] && a["event"] == b["event"]
}

pub(super) fn check_first(db: &Connection, thread: &str, key: &str, body: &str) -> Result<()> {
    let Some(incoming) = read(thread, key, body) else {
        return Ok(());
    };
    if incoming.get("previous_revision").is_some() {
        return Err("An edit must amend its original relay".into());
    }
    let mut statement = db.prepare(
        "SELECT substr(body,1,instr(body,char(10)||char(10))-1) FROM workspace_comments
         WHERE id GLOB 'mcp-*' AND json_extract(source,'$.record.relay')=1",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let prior = metadata(row.get_ref(0)?.as_str()?).ok_or("Unreadable relay identity")?;
        if same_event(&prior, &incoming) {
            return Err("Another revision needs the current previous_revision".into());
        }
    }
    Ok(())
}

pub(super) fn check_edit(
    db: &Connection,
    thread: &str,
    comment: &str,
    key: &str,
    body: &str,
) -> Result<bool> {
    let original: Option<String> = db.query_row(
        "SELECT body FROM workspace_comments WHERE id=?1 AND thread=?2 AND json_extract(source,'$.record.relay')=1",
        [comment,thread], |row| row.get(0),
    ).optional()?;
    let Some(original) = original else {
        return Ok(false);
    };
    let prior = match super::amendments::latest(db, comment)? {
        Some(edit) => read(thread, &edit.id, &edit.body),
        None => read(thread, comment, &original),
    }
    .ok_or("Unreadable current revision")?;
    let next = read(thread, key, body).ok_or("A relay edit needs a valid source and revision")?;
    if !same_event(&prior, &next) || next["previous_revision"] != prior["revision"] {
        return Err("This edit does not follow the current revision of this relay".into());
    }
    Ok(true)
}

pub(super) fn valid(fields: &[&str], args: &Value) -> bool {
    let previous = args.get("previous_revision");
    if let Some(value) = previous
        && (!fields.contains(&"role")
            || value.as_str().is_none_or(|s| s.trim().is_empty())
            || value == &args["revision"])
    {
        return false;
    }
    args.as_object().map(Map::len) == Some(fields.len() + usize::from(previous.is_some()))
        && fields
            .iter()
            .all(|&field| args[field].as_str().is_some_and(|s| !s.trim().is_empty()))
}
