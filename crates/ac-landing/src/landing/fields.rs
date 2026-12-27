use super::Result;
use serde_json::Value;

pub(super) fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    Ok(v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing {key}"))?)
}

pub(super) fn rows<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    Ok(v[key].as_array().ok_or_else(|| format!("Missing {key}"))?)
}
