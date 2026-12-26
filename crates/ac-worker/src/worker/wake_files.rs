use super::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const TASKS_ENV: &str = "AC_CRON_TASKS";
pub(super) const MEMBER_ENV: &str = "AC_CRON_MEMBER";
const MARKER: &str = "cron-wake.json";
const MEMBER: &str = "cron-member.json";

fn beside(tree: &Path, name: &str) -> Result<PathBuf> {
    Ok(tree.parent().ok_or("Slot tree has no parent")?.join(name))
}

pub(super) fn marker(tree: &Path) -> Result<PathBuf> {
    beside(tree, MARKER)
}

pub(super) fn group_file(tree: &Path) -> Result<PathBuf> {
    beside(tree, "cron-wake.group")
}

pub(super) fn tasks_file(tree: &Path) -> Result<PathBuf> {
    beside(tree, "cron-wake.tasks")
}

pub(super) fn member_file(tree: &Path) -> Result<PathBuf> {
    beside(tree, MEMBER)
}

pub(super) fn progress_file(tree: &Path) -> Result<PathBuf> {
    beside(tree, "cron-progress.json")
}

pub(super) fn remove_all(tree: &Path) -> Result<()> {
    for file in [member_file, progress_file, tasks_file, marker, group_file] {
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

pub(super) fn bind(path: &Path, task: &str, sortie: &str) -> Result<()> {
    if path.file_name().and_then(|n| n.to_str()) != Some(MEMBER) {
        return Err("Not a cron turn binding".into());
    }
    let marker: Value = serde_json::from_slice(&fs::read(path.with_file_name(MARKER))?)?;
    let claim = marker["token"].as_str().ok_or("Cron marker has no claim")?;
    replace(path, &json!({"claim":claim,"task":task,"sortie":sortie}))
}

pub fn apply(
    endpoint: &str,
    credential: &str,
    acting: Option<&Path>,
    request: &Value,
) -> Result<Value> {
    mark('-', request)?;
    let credential = Path::new(credential);
    let receipt =
        crate::client::acting_call(endpoint, credential, acting, "commands", Some(request));
    if receipt
        .as_ref()
        .is_err_and(|e| e.is::<crate::client::Refused>())
    {
        let _ = mark('+', request);
    }
    let receipt = receipt?;
    bind_turn(request, &receipt);
    Ok(receipt)
}

fn mark(sign: char, request: &Value) -> Result<()> {
    use std::io::Write;
    let Some(path) = std::env::var_os(TASKS_ENV) else {
        return Ok(());
    };
    let task = request["command"]["task"].as_str().unwrap_or_default();
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?
        .write_all(format!("{sign}{task}\n").as_bytes())?;
    Ok(())
}

fn bind_turn(request: &Value, receipt: &Value) {
    let Some(path) = std::env::var_os(MEMBER_ENV).map(PathBuf::from) else {
        return;
    };
    let command = &request["command"];
    let sortie = match command["operation"].as_str() {
        Some("take") => receipt["result"]["key"].as_str(),
        Some("report" | "wait") => command["sortie"].as_str(),
        _ => None,
    };
    let (Some(task), Some(sortie)) = (command["task"].as_str(), sortie) else {
        return;
    };
    let _ = bind(&path, task, sortie);
}

#[test]
fn a_turn_binding_is_written_only_beside_a_cron_marker_for_its_claim() {
    let dir = tempfile::tempdir().unwrap();
    let binding = dir.path().join(MEMBER);
    assert!(bind(&binding, "task", "sortie").is_err(), "no marker");
    fs::write(dir.path().join("cron-wake.json"), r#"{"token":"3.7"}"#).unwrap();
    assert!(bind(&dir.path().join("elsewhere.json"), "task", "sortie").is_err());
    bind(&binding, "task", "sortie").unwrap();
    let written: Value = serde_json::from_slice(&fs::read(&binding).unwrap()).unwrap();
    assert_eq!(
        written,
        json!({"claim":"3.7","task":"task","sortie":"sortie"})
    );
}
