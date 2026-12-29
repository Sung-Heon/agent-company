use super::Result;
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const OWNER_ENV: &str = "AC_CRON_OWNER";
const MARKER: &str = "cron-wake.json";

fn beside(tree: &Path, name: &str) -> Result<PathBuf> {
    Ok(tree.parent().ok_or("Slot tree has no parent")?.join(name))
}

pub(super) fn marker(tree: &Path) -> Result<PathBuf> {
    beside(tree, MARKER)
}

pub(super) fn group_file(tree: &Path) -> Result<PathBuf> {
    beside(tree, "cron-wake.group")
}

pub(super) fn progress_file(tree: &Path) -> Result<PathBuf> {
    beside(tree, "cron-progress.json")
}

pub(super) fn remove_all(tree: &Path) -> Result<()> {
    for file in [progress_file, marker, group_file] {
        remove(&file(tree)?)?;
    }
    Ok(())
}

pub(super) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub(super) fn record(slot: &Value) -> Option<Value> {
    let path = marker(Path::new(slot["tree"].as_str()?)).ok()?;
    let record: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let same = record["token"] == slot["token"] && record["owner"] == slot["owner"];
    same.then_some(record)
}

pub(super) fn replace(path: &Path, value: &impl Serialize) -> Result<()> {
    let staged = path.with_extension("json.new");
    fs::write(&staged, serde_json::to_vec(value)?)?;
    fs::rename(staged, path)?;
    Ok(())
}

pub(super) fn prefix(owner: &str) -> String {
    format!("c{}.", &crate::storage::digest(owner.as_bytes())[..16])
}

fn prefixed(owner: Option<&str>, request: &Value) -> Value {
    let mut request = request.clone();
    if let Some(owner) = owner
        && request["command"]["operation"] == "take"
        && let Some(key) = request["key"].as_str()
        && key.len() <= 96
        && crate::journal::store::validate_key(key).is_ok()
    {
        let prefix = prefix(owner);
        let joined = format!("{prefix}{key}");
        request["key"] = if joined.len() <= 96 {
            joined.into()
        } else {
            format!("{prefix}{}", &crate::storage::digest(key.as_bytes())[..32]).into()
        };
    }
    request
}

pub fn apply(
    endpoint: &str,
    credential: &str,
    acting: Option<&Path>,
    request: &Value,
) -> Result<Value> {
    let owner = std::env::var(OWNER_ENV).ok();
    apply_as(owner.as_deref(), endpoint, credential, acting, request)
}

pub(super) fn apply_as(
    owner: Option<&str>,
    endpoint: &str,
    credential: &str,
    acting: Option<&Path>,
    request: &Value,
) -> Result<Value> {
    let request = prefixed(owner, request);
    let credential = Path::new(credential);
    crate::client::acting_call(endpoint, credential, acting, "commands", Some(&request))
}

#[test]
fn a_turn_prefix_is_stable_and_keeps_keys_within_the_workspace_limit() {
    use serde_json::json;
    let cli = ac_agents::worker::TURNS[0].name;
    let owner = format!("cron2-boot:1:{cli}");
    let other = format!("cron2-other:1:{cli}");
    let request = json!({"key":"take-task","command":{"operation":"take","task":"t"}});
    let first = prefixed(Some(&owner), &request);
    assert_eq!(first, prefixed(Some(&owner), &request));
    assert!(first["key"].as_str().unwrap().starts_with(&prefix(&owner)));
    assert_ne!(first["key"], prefixed(Some(&other), &request)["key"]);
    let comment = json!({"key":"retry", "command":{"operation":"comment"}});
    assert_eq!(prefixed(Some(&owner), &comment), comment);
    let mut long = request.clone();
    for key in [String::new(), "k".repeat(97), "bad key".to_string()] {
        long["key"] = key.into();
        assert_eq!(prefixed(Some(&owner), &long), long);
    }
    long["key"] = "k".repeat(96).into();
    assert!(prefixed(Some(&owner), &long)["key"].as_str().unwrap().len() <= 96);
    assert_eq!(prefixed(None, &request), request);
}
