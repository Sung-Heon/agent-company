use super::Result;
use serde_json::{Map, Value, json};

pub const STATEMENT: &[&str] = &["conversation", "event", "revision", "text", "role"];
pub const GOAL: &[&str] = &["key", "title", "intent"];
pub const LABEL: &str = "Unverified user quote relayed by a session";

pub fn statement_id(args: &Value) -> Value {
    json!([args["conversation"], args["event"], args["revision"]])
}

pub fn request_key(thread: &str, tool: &str, identity: Value) -> Result<String> {
    let digest = crate::storage::digest(&serde_json::to_vec(&json!([thread, tool, identity]))?);
    Ok(format!("mcp-{digest}"))
}

pub const GOAL_LABEL: &str = "Session goal proposal";

pub fn goal_proposal(thread: &str, key: &str, body: &str) -> Option<Value> {
    let (label, raw) = body.split_once('\n')?;
    if label != GOAL_LABEL || !key.starts_with("mcp-") {
        return None;
    }
    let args: Value = serde_json::from_str(raw).ok()?;
    (valid(GOAL, &args) && request_key(thread, "propose_goal", args["key"].clone()).ok()? == key)
        .then(|| json!({"title":args["title"],"intent":args["intent"]}))
}

pub fn metadata(header: &str) -> Option<Value> {
    let (label, json) = header.split_once('\n')?;
    if label != LABEL {
        return None;
    }
    serde_json::from_str(json).ok()
}

pub fn read(thread: &str, key: &str, body: &str) -> Option<Value> {
    let (header, text) = body.split_once("\n\n")?;
    let mut args = metadata(header)?;
    args.as_object_mut()?.insert("text".into(), json!(text));
    (valid(STATEMENT, &args)
        && args["role"] == "user"
        && request_key(thread, "record_statement", statement_id(&args)).ok()? == key)
        .then_some(args)
}

pub fn same_event(a: &Value, b: &Value) -> bool {
    a["conversation"] == b["conversation"] && a["event"] == b["event"]
}

pub fn valid(fields: &[&str], args: &Value) -> bool {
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
