use super::{Result, generated, seat_settings};
use crate::slots;
use rusqlite::Connection;
use serde_json::Value;

pub(super) const STATE: &str = "state?seat=true";

pub struct Status {
    pub enabled: bool,
    pub seat: seat_settings::Settings,
    pub version: u64,
}

pub fn status(db: &Connection) -> Status {
    let seat = seat_settings::settings(db).unwrap_or_default();
    Status {
        enabled: seat.enabled,
        version: seat.version,
        seat,
    }
}

pub(super) fn candidates(view: &Value, main: &str) -> Vec<String> {
    let tasks = view["journal"]["tasks"].as_array();
    let threads = view["threads"].as_array();
    let questions = view["questions"].as_array();
    let goals = view["goals"].as_array();
    let sessions = view["sessions"].as_array();
    let (Some(tasks), Some(threads), Some(questions), Some(goals), Some(sessions)) =
        (tasks, threads, questions, goals, sessions)
    else {
        return Vec::new();
    };
    let registered: std::collections::HashSet<&str> = sessions
        .iter()
        .filter_map(|session| session["id"].as_str())
        .collect();
    let mut out: Vec<String> = Vec::new();
    for task in tasks {
        let id = task["id"].as_str().unwrap_or("");
        let ready = task["state"]["phase"] == "ready";
        let taken = !task["current_sortie"].is_null();
        if id.is_empty() || !generated::seat_candidate(ready, taken, false, false, true, true) {
            continue;
        }
        let target = serde_json::json!({"kind":"task","id":id});
        let Some(thread) = threads.iter().find(|t| t["target"] == target) else {
            continue;
        };
        let held = thread["hold_seconds"].as_u64().unwrap_or(0) > 0;
        if !generated::seat_candidate(ready, taken, held, false, true, true) {
            continue;
        }
        let predecessor = questions.iter().any(|q| {
            q["current"] == true
                && q["answer"].is_null()
                && (q["thread"]
                    .as_str()
                    .is_some_and(|th| th == thread["id"].as_str().unwrap_or(""))
                    || q["affects"].as_array().is_some_and(|a| a.contains(&target)))
        });
        let mission = task["mission"].as_str().unwrap_or("");
        let goal_ok = goals.iter().any(|g| {
            g["mission"] == mission
                && g["work"]
                    .as_array()
                    .is_some_and(|w| w.iter().any(|x| x["task"] == id && x["undecided"] == false))
        });
        let routed = match thread["session"].as_str() {
            None => true,
            Some(session) => session == main || !registered.contains(session),
        };
        if generated::seat_candidate(ready, taken, held, predecessor, routed, goal_ok) {
            out.push(id.to_owned());
        }
    }
    let order = view["order"].as_array().map_or(&[][..], Vec::as_slice);
    out.sort_by_key(|id| order.iter().position(|o| o == id).unwrap_or(usize::MAX));
    out
}
pub(super) fn available(
    view: &Value,
    main: &str,
    landing: impl FnOnce() -> Result<u64>,
) -> Result<(Vec<String>, bool)> {
    let mut list = candidates(view, main);
    let before = list.len();
    if before > 0 && generated::landing_full(landing()?) {
        list.retain(|id| {
            super::repository(view, &serde_json::json!(id)).is_ok_and(|slug| slug != "ac")
        });
    }
    let blocked = before > 0 && list.is_empty();
    Ok((list, blocked))
}

pub(super) fn free_slots() -> Result<usize> {
    slots::availability().map(|(free, _)| free)
}

#[cfg(test)]
#[path = "seat_tests.rs"]
mod tests;
