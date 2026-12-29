use super::{Result, client, generated};
use crate::journal::generated::Phase;
use serde_json::{Value, json};
use std::path::Path;

pub(super) const BEFORE_CLAIM: usize = 5;

const LINE: &str = "Use the member skill (.agents/skills/member/SKILL.md in this checkout) to advance the team along its goals: no task is assigned, so take one ready task listed below (or continue one that stopped), reading it with `ac workspace task` and never the whole workspace with `show`, carry it to a report or a wait, then end your turn. If a take is refused because another member took it first, take another.";

pub(super) struct Turn<'a> {
    pub ac: &'a Path,
    pub endpoint: &'a str,
    pub key: &'a Path,
    pub scratch: &'a str,
    pub stopped: Option<&'a Stopped>,
    pub tasks: &'a [String],
    pub not_now: &'a [String],
}

pub(super) fn prompt(turn: &Turn) -> String {
    let Turn {
        ac,
        endpoint,
        key,
        scratch,
        stopped,
        tasks,
        not_now,
    } = turn;
    let (opening, resume) = match stopped {
        Some(Stopped {
            task,
            sortie,
            handoff: branch,
            continues,
            ..
        }) => (
            LINE.replace(
                "no task is assigned, so take one ready task listed below (or continue one that stopped)",
                "the wake already took this turn's task",
            ),
            format!(
                "First work on task {task} with its existing sortie {sortie} {}; if Git refuses the branch because another work copy holds it, work on a detached HEAD at its tip and push HEAD:refs/heads/{branch}. Read its full task conversation and acknowledge each incoming current digest before reporting or waiting with that sortie; do not take it again or any other task.",
                continues.as_ref().map_or_else(
                    || format!("from the saved commits of its handoff branch {branch}"),
                    |saved| format!(
                        "from its saved commit {saved}: git fetch, then use the tip of its handoff branch {branch} only if `git merge-base --is-ancestor {saved} origin/{branch}` succeeds, else check out {saved}; if origin lacks it, wait and say so"
                    )
                )
            ),
        ),
        None => (
            LINE.replace(" (or continue one that stopped)", ""),
            "Take only a ready task. Read its full task conversation and acknowledge each incoming current digest before reporting or waiting.".to_owned(),
        ),
    };
    let (takeable, instructions) = if stopped.is_some() {
        (
            "none: the wake already took this turn's task".to_owned(),
            "Do not take another task.".to_owned(),
        )
    } else {
        (
            format!(
                "best first by the shared selection (first {} of {}): {}",
                tasks.len().min(8),
                tasks.len(),
                listed(tasks)
            ),
            "A listed released wait is ready too. Take a task with `ac workspace apply` from this checkout. When its receipt has `continues`, do what that says first.".to_owned(),
        )
    };
    format!(
        "{opening}\nAC is `{}`, ENDPOINT is `{endpoint}` and KEY is {}. Write all workspace request files and other temporary files in `{scratch}`, not in the checkout. {resume} Leave every other running or waiting task alone: a live member may hold it. Other members run under your session name at the same time, so commit on and push only your task's handoff branch, which your take receipt names as handoff. Takeable now, {takeable}. {instructions} Not takeable now, so do not take: {}. If a take is refused, read `{} workspace select {endpoint} {}` again and take its first candidate.",
        ac.display(),
        key.display(),
        listed(not_now),
        ac.display(),
        key.display(),
    )
}

pub(super) fn returnable(board: &Value) -> Vec<(String, u64)> {
    let Some(actor) = board["actor"].as_str() else {
        return Vec::new();
    };
    let tasks = board["journal"]["tasks"].as_array();
    let mut held: Vec<(bool, String, u64)> = board["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|thread| thread["session"] == actor && thread["target"]["kind"] == "task")
        .filter_map(|thread| {
            let task = tasks?
                .iter()
                .find(|task| task["id"] == thread["target"]["id"])?;
            let phase: Phase = serde_json::from_value(task["state"]["phase"].clone()).ok()?;
            if !generated::cron_return(phase == Phase::Running, phase == Phase::Waiting) {
                return None;
            }
            Some((
                phase != Phase::Ready,
                thread["id"].as_str()?.to_owned(),
                thread["generation"].as_u64()?,
            ))
        })
        .collect();
    held.sort_by_key(|(later, ..)| *later);
    held.into_iter()
        .map(|(_, thread, generation)| (thread, generation))
        .collect()
}

pub(super) fn give_back(
    endpoint: &str,
    key: &Path,
    board: &Value,
    threads: &[(String, u64)],
) -> Result<(usize, Vec<String>)> {
    let actor = board["actor"].as_str().ok_or("Board has no actor")?;
    let mut refused = Vec::new();
    for (thread, generation) in threads {
        let command = json!({"operation":"return_thread","thread":thread,"generation":generation,"session":actor});
        let digest = crate::storage::digest(thread.as_bytes());
        let request = json!({"key":format!("{actor}-return-{}-{generation}", &digest[..16]),"acting":null,"command":command});
        if let Err(error) = client::acting_call(endpoint, key, None, "commands", Some(&request)) {
            refused.push(format!("{thread}: {error}"));
        }
    }
    Ok((threads.len() - refused.len(), refused))
}

pub(super) fn listed(rows: &[String]) -> String {
    match rows {
        [] => "none".to_owned(),
        _ => rows[..rows.len().min(8)].join(", "),
    }
}

pub(super) fn give_back_or_say(
    endpoint: &str,
    key: &Path,
    board: &Value,
    threads: &[(String, u64)],
) -> (usize, Vec<String>) {
    give_back(endpoint, key, board, threads).unwrap_or_else(|error| (0, vec![error.to_string()]))
}

pub(super) type Settled = (Value, Option<Value>, Vec<String>, Vec<(String, u64)>);

pub(super) fn settle_routes(endpoint: &str, key: &Path, board: Value) -> Result<Settled> {
    let mut routes = returnable(&board);
    let later = routes.split_off(routes.len().min(BEFORE_CLAIM));
    let (returned, refused) = give_back_or_say(endpoint, key, &board, &routes);
    let after = if returned > 0 {
        Some(crate::next_work::cron_call(endpoint, key)?)
    } else {
        None
    };
    Ok((board, after, refused, later))
}

pub(super) fn open_uncovered(endpoint: &str, key: &Path, board: &Value) -> (Value, Option<Value>) {
    let mission = &board["uncovered"]["mission"];
    match super::next_create::open(endpoint, key, board) {
        Ok(None) => (Value::Null, None),
        Ok(Some(task)) => match crate::next_work::cron_call(endpoint, key) {
            Ok(after) => (json!({"task": task, "mission": mission}), Some(after)),
            Err(error) => (
                json!({"task": task, "mission": mission, "board": error.to_string()}),
                None,
            ),
        },
        Err(error) => (
            json!({"mission": mission, "error": error.to_string()}),
            None,
        ),
    }
}

pub(super) fn sorties(board: &Value) -> Vec<String> {
    board["journal"]["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|task| task["state"]["phase"] == "running" || task["state"]["phase"] == "waiting")
        .filter_map(|task| task["current_sortie"].as_str().map(str::to_owned))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stopped {
    pub(super) task: String,
    pub(super) sortie: String,
    pub(super) handoff: String,
    pub(super) fresh: bool,
    pub(super) unread: Vec<String>,
    pub(super) continues: Option<String>,
}

const PLACED: time::Duration = time::Duration::minutes(20);

fn fresh(taken: &Value, now: time::OffsetDateTime) -> bool {
    taken
        .as_str()
        .and_then(super::super::task_time::timestamp)
        .is_none_or(|taken| now - taken < PLACED)
}

pub(super) fn stopped(board: &Value) -> Vec<Stopped> {
    let Some(actor) = board["actor"].as_str() else {
        return Vec::new();
    };
    board["journal"]["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|task| {
            let phase = task["state"]["phase"].as_str()?;
            let id = task["id"].as_str()?;
            let sortie = task["current_sortie"].as_str()?;
            let routed = board["threads"].as_array()?.iter().any(|t| {
                t["target"]["kind"] == "task" && t["target"]["id"] == id && t["session"] == actor
            });
            let unread: Vec<String> = task["unread"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect();
            let taken = task["sorties"]
                .as_array()?
                .iter()
                .find(|s| s["id"] == sortie && s["owner"] == actor)?;
            let (running, waiting) = (phase == "running", phase == "waiting");
            let resumes = generated::cron_resume(running, waiting, !unread.is_empty());
            (routed && resumes && task["works"] != false).then(|| Stopped {
                task: id.to_owned(),
                sortie: sortie.to_owned(),
                handoff: super::handoff_branch(actor, id),
                fresh: fresh(&taken["recorded_at"], time::OffsetDateTime::now_utc()),
                unread,
                continues: task["continues"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

pub(super) fn withheld(board: &Value) -> bool {
    board["selection"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|row| row["candidate"] != true && crate::next_work::unstarted(row))
}

fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or("").to_owned()
}

fn shown(row: &Value) -> String {
    format!(
        "{} ({}, {}{})",
        text(row, "task"),
        text(row, "ground"),
        text(row, "repository"),
        if row["phase"] == "waiting" {
            ", released wait"
        } else {
            ""
        }
    )
}

pub(super) fn candidates(board: &Value) -> Vec<Value> {
    board["selection"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["candidate"] == true)
        .cloned()
        .collect()
}

pub(super) fn take(
    owner: &str,
    actor: &str,
    endpoint: &str,
    key: &Path,
    row: Option<Value>,
) -> Result<Option<Stopped>> {
    let Some(row) = row else {
        return Ok(None);
    };
    let task = row["task"].as_str().ok_or("Selection row has no task")?;
    let expected = row["expected"].clone();
    if !expected.is_object() {
        return Err("Selection row carries no take basis; update the server".into());
    }
    let digest = crate::storage::digest(task.as_bytes());
    let request = json!({"key":format!("take-{}-{}-{}", &digest[..16],
        expected["generation"], expected["revision"]),
        "command":{"operation":"take","task":task,"expected":expected}});
    let credential = key.to_str().ok_or("Invalid credential path")?;
    let receipt = super::wake_files::apply_as(Some(owner), endpoint, credential, None, &request)?;
    let sortie = receipt["result"]["key"]
        .as_str()
        .ok_or("Take receipt has no sortie")?
        .to_owned();
    Ok(Some(Stopped {
        task: task.to_owned(),
        sortie,
        handoff: super::handoff_branch(actor, task),
        fresh: true,
        unread: Vec::new(),
        continues: row["continues"].as_str().map(str::to_owned),
    }))
}

pub(super) fn ready(board: &Value) -> (Vec<String>, Vec<String>) {
    let takeable = candidates(board).iter().map(shown).collect();
    let not_now = board["selection"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["candidate"] != true && crate::next_work::unstarted(row))
        .map(|row| {
            let codes: Vec<String> = row["blocked"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|b| text(b, "code"))
                .collect();
            format!("{} ({})", text(row, "task"), codes.join(", "))
        })
        .collect();
    (takeable, not_now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_finished_task_routes_are_given_back() {
        let b = json!({"actor":"cron","journal":{"tasks":[
            {"id":"run","state":{"phase":"running"}},
            {"id":"done","state":{"phase":"reported"}},
            {"id":"wait","state":{"phase":"waiting"}},
            {"id":"rej","state":{"phase":"ready"}}
        ]},"threads":[
            {"id":"t1","generation":4,"session":"cron","target":{"kind":"task","id":"run"}},
            {"id":"t2","generation":5,"session":"cron","target":{"kind":"task","id":"done"}},
            {"id":"t3","generation":6,"session":"cron","target":{"kind":"task","id":"wait"}},
            {"id":"t4","generation":7,"session":"cron","target":{"kind":"task","id":"rej"}},
            {"id":"t5","generation":8,"session":"other","target":{"kind":"task","id":"done"}},
            {"id":"t6","generation":9,"session":"cron","target":{"kind":"session","id":"cron"}}
        ]});
        assert_eq!(returnable(&b), [("t4".into(), 7), ("t2".into(), 5)]);
    }

    #[test]
    fn only_owned_current_running_or_newly_corrected_waiting_work_resumes() {
        let mut b = json!({"actor":"cron","journal":{"tasks":[
            {"id":"r","state":{"phase":"running"},"current_sortie":"s","sorties":[{"id":"s","owner":"cron"}]},
            {"id":"w","state":{"phase":"waiting"},"current_sortie":"t","sorties":[{"id":"t","owner":"cron"}]},
            {"id":"other","state":{"phase":"running"},"current_sortie":"u","sorties":[{"id":"u","owner":"other"}]}
        ]},"threads":[{"id":"tr","target":{"kind":"task","id":"r"},"session":"cron"},{"id":"tw","target":{"kind":"task","id":"w"},"session":"cron"}]});
        let named = |b: &Value| -> Vec<String> {
            let all = stopped(b).into_iter();
            all.map(|s| format!("{} {}", s.task, s.sortie)).collect()
        };
        assert_eq!(named(&b), ["r s"]);
        b["journal"]["tasks"][1]["unread"] = json!(["m1"]);
        assert_eq!(named(&b), ["r s", "w t"]);
        b["threads"][0]["session"] = json!("other");
        assert_eq!(named(&b), ["w t"]);
    }

    #[test]
    fn a_failed_take_is_retried_with_one_turn_key_and_returns_the_journal_sortie() {
        crate::test_child::in_a_child(|root| {
            let key = root.join("w.key");
            std::fs::write(&key, "w:secret").unwrap();
            let body = json!({"result":{"key":"ws-sortie"}}).to_string();
            let (base, requests) = crate::test_http::serve(vec![(500, "no".into()), (200, body)]);
            let endpoint = format!("{base}/agent-company");
            let row = json!({"task":"ws-t","expected":{"mission_revision":1,"revision":1,"generation":1}});
            let owner = "cron2-b:1:test";
            assert!(
                take(owner, "cron", &endpoint, &key, None)
                    .unwrap()
                    .is_none()
            );
            assert!(take(owner, "cron", &endpoint, &key, Some(row.clone())).is_err());
            let taken = take(owner, "cron", &endpoint, &key, Some(row))
                .unwrap()
                .unwrap();
            assert_eq!(taken.sortie, "ws-sortie");
            let requests = requests.lock().unwrap();
            let keys: Vec<String> = requests
                .iter()
                .map(|request| {
                    let body = request.split("\r\n\r\n").nth(1).unwrap();
                    let request: Value = serde_json::from_str(body).unwrap();
                    assert_eq!(request["command"]["task"], "ws-t");
                    request["key"].as_str().unwrap().to_owned()
                })
                .collect();
            assert_eq!(keys[0], keys[1]);
            assert!(keys[0].starts_with(&super::super::wake_files::prefix(owner)));
        });
    }

    #[test]
    fn a_take_is_fresh_for_twenty_minutes_and_while_its_time_is_unknown() {
        let now = super::super::super::task_time::timestamp("2026-12-22T01:00:00Z").unwrap();
        let at = |taken: Value| fresh(&taken, now);
        assert!(at(json!("2026-12-22T00:40:01Z")));
        assert!(!at(json!("2026-12-22T00:40:00Z")));
        assert!(at(json!("not a time")));
        assert!(at(Value::Null));
    }

    #[test]
    fn only_selection_candidates_wake_a_member_and_blocked_ready_work_is_named() {
        let board = json!({"selection": [
            {"task": "b", "candidate": true, "phase": "ready", "ground": "recovery", "repository": "ac"},
            {"task": "d", "candidate": true, "phase": "ready", "ground": "goal", "repository": "ac"},
            {"task": "w", "candidate": true, "phase": "waiting", "ground": "recovery", "repository": "ac"},
            {"task": "h", "candidate": false, "phase": "ready",
                "blocked": [{"code": "thread_held"}]},
            {"task": "c", "candidate": false, "phase": "running", "blocked": [{"code": "phase"}]},
        ]});
        let (takeable, not_now) = ready(&board);
        assert_eq!(
            takeable,
            [
                "b (recovery, ac)",
                "d (goal, ac)",
                "w (recovery, ac, released wait)"
            ]
        );
        assert_eq!(not_now, ["h (thread_held)"]);
        let phase_only = json!({"journal": {"tasks": [{"id": "x", "state": {"phase": "ready"}}]}});
        assert!(ready(&phase_only).0.is_empty());
    }
}
