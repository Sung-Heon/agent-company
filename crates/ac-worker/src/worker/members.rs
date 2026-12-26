use super::{
    overlord, pane,
    progress::{Claim, Kind, Processes, RECORD, load, millis, observe},
    slot_files, wake_files,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Member {
    pub slot: u64,
    pub agent: Option<String>,
    pub name: Option<String>,
    pub task: Option<String>,
    pub sortie: Option<String>,
    pub kinds: Vec<Kind>,
    pub sampled_at: u64,
    pub advanced_at: u64,
    pub readable: bool,
    pub candidate: bool,
}

fn pid(text: &str) -> Option<i32> {
    text.trim().parse().ok().filter(|p: &i32| *p > 1)
}

fn written(path: &Path) -> Option<u64> {
    millis(fs::metadata(path).ok()?.modified().ok()?)
}

fn turn(pane: &overlord::Pane) -> Option<u64> {
    [&pane.task["started_at"], &pane.task["finished_at"]]
        .into_iter()
        .filter_map(Value::as_u64)
        .max()
}

pub(super) fn pane_claim<'a>(
    token: &'a str,
    tree: &'a Path,
    files: &Path,
    record: &Value,
    pane: Option<&overlord::Pane>,
    sortie: Option<String>,
) -> Claim<'a> {
    let agent = fs::read_to_string(files.join("agent"))
        .ok()
        .and_then(|t| pid(&t));
    Claim {
        token,
        tree,
        record: files.join(RECORD),
        launcher: record["pid"].as_i64().and_then(|p| i32::try_from(p).ok()),
        excluded: agent.into_iter().collect(),
        log: None,
        turn: pane.and_then(turn),
        started: written(&files.join("worker.json")),
        sortie,
    }
}

struct Described<'a> {
    claim: Claim<'a>,
    agent: Option<String>,
    task: Option<String>,
    sortie: Option<String>,
}

fn describe<'a>(
    slot: &Value,
    wake: Option<&str>,
    token: &'a str,
    tree: &'a Path,
    panes: &[overlord::Pane],
) -> Option<Described<'a>> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    if let Some(cli) = wake {
        let marker = wake_files::record(slot)?;
        let launcher = fs::read_to_string(wake_files::group_file(tree).ok()?)
            .ok()
            .and_then(|t| pid(&t));
        let bound = fs::read(wake_files::member_file(tree).ok()?)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(|b| b["claim"] == token)
            .unwrap_or_default();
        let sortie = text(&bound["sortie"]);
        return Some(Described {
            claim: Claim {
                token,
                tree,
                record: wake_files::progress_file(tree).ok()?,
                launcher,
                excluded: Vec::new(),
                log: marker["log"].as_str().map(PathBuf::from),
                turn: None,
                started: written(&wake_files::marker(tree).ok()?),
                sortie: sortie.clone(),
            },
            agent: Some(cli.to_owned()),
            task: text(&bound["task"]),
            sortie,
        });
    }
    let files = slot_files::control(tree).ok()?;
    let record: Value = serde_json::from_slice(&fs::read(files.join("worker.json")).ok()?).ok()?;
    let child = fs::read_to_string(files.join("agent")).ok();
    let shown = panes
        .iter()
        .find(|p| pane::recorded(&record, child.as_deref(), p) && pane::agent(p));
    Some(Described {
        claim: pane_claim(token, tree, &files, &record, shown, None),
        agent: text(&record["agent"]),
        task: text(&record["task"]),
        sortie: None,
    })
}

pub(super) fn members(base: &str, now: u64) -> Option<Vec<Member>> {
    let list = crate::slots::list().ok()?;
    let processes = Processes::read();
    let listed = overlord::sessions(base).ok();
    let panes = listed.as_deref().unwrap_or_default();
    let mut found = Vec::new();
    for slot in list["slots"].as_array().into_iter().flatten() {
        let (Some(owner), Some(tree), Some(token)) = (
            slot["owner"].as_str(),
            slot["tree"].as_str(),
            slot["token"].as_str(),
        ) else {
            continue;
        };
        let wake = owner
            .starts_with("cron2-")
            .then(|| owner.rsplit(':').next().unwrap_or_default());
        let mut row = Member {
            slot: crate::slots::parse_token(token).map_or(0, |(slot, _)| slot as u64),
            name: wake.is_none().then(|| owner.to_owned()),
            ..Member::default()
        };
        if let Some(seen) = describe(slot, wake, token, Path::new(tree), panes) {
            (row.agent, row.task) = (seen.agent, seen.task);
            if listed.is_none() && wake.is_none() {
                if let Some(last) = load(&seen.claim.record, token) {
                    row.kinds = last.kinds;
                    row.sampled_at = last.sampled_at;
                    row.advanced_at = last.advanced_at;
                }
            } else if let Ok(state) = observe(&seen.claim, Some(&processes), now) {
                row.sortie = seen.sortie.or(state.sortie);
                row.kinds = state.kinds;
                row.sampled_at = state.sampled_at;
                row.advanced_at = state.advanced_at;
                row.readable = state.readable;
                row.candidate = state.candidate;
            }
        }
        found.push(row);
    }
    Some(found)
}

#[cfg(test)]
#[path = "members_tests.rs"]
mod tests;
