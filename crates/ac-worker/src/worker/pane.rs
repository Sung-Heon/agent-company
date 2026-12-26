use super::{
    Result,
    overlord::{self, Pane},
    slot_files,
};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn recorded(record: &Value, child: Option<&str>, pane: &Pane) -> bool {
    let shell = json!(pane.pid) == record["pid"] && json!(pane.started) == record["started"];
    json!(pane.pane) == record["pane"]
        && (shell || child.is_some_and(|child| child.trim() == pane.pid.to_string()))
}

pub(super) fn agent(pane: &Pane) -> bool {
    pane.agent != "shell" && !pane.state_approx
}

pub(super) fn live_in_slot(
    base: &str,
    record_cwd: &str,
    tree: &Path,
) -> Result<Option<(String, String)>> {
    let sessions = overlord::sessions(base)?;
    let live = sessions.into_iter().find(|pane| {
        (pane.cwd == record_cwd || slot_files::launch_dir(tree, &pane.cwd)) && agent(pane)
    });
    Ok(live.map(|pane| (pane.pane, pane.agent)))
}

pub(super) fn request_exit(
    base: &str,
    worker: &ac_agents::worker::Worker,
    (pane, session): (&str, &str),
    request: &str,
) -> Result<Option<String>> {
    let id = format!("{request}-exit");
    if worker.exit_key {
        overlord::exit_key(base, pane, session, &id, worker.exit)
    } else {
        overlord::keys(base, pane, Some(session), &id, worker.exit)
    }
}
