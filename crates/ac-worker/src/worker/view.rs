//! Reads of the workspace view a starter or a follower holds.
use super::Result;
use serde_json::{Value, json};

pub(super) fn named<'a>(list: &'a Value, key: &str, id: &Value) -> Option<&'a Value> {
    list.as_array()?.iter().find(|item| item[key] == *id)
}

pub(super) fn source(view: &Value, task: &Value) -> Result<Value> {
    let tasks = &view["journal"]["tasks"];
    let task = named(tasks, "id", task).ok_or("The workspace has no such task")?;
    let mission = named(&view["journal"]["missions"], "id", &task["mission"]);
    let revisions = mission.ok_or("The task has no mission")?["revisions"].as_array();
    let last = revisions.and_then(|revisions| revisions.last());
    Ok(last.ok_or("The mission has no revision")?["source"].clone())
}

/// The repository a task's worker starts in: the task's own, else its goal's, else the home one.
pub fn repository(view: &Value, task: &Value) -> Result<String> {
    let task =
        named(&view["journal"]["tasks"], "id", task).ok_or("The workspace has no such task")?;
    let mission = named(&view["journal"]["missions"], "id", &task["mission"]);
    let slug = |value: Option<&Value>| value.and_then(|v| v.as_str()).map(str::to_owned);
    Ok(crate::repositories::generated::repository_of(
        &slug(task.get("repository")),
        &slug(mission.and_then(|m| m.get("repository"))),
    ))
}

/// The task's own conversation, refused while another session is working the task.
pub(super) fn conversation<'a>(view: &'a Value, task: &Value, name: &str) -> Result<&'a Value> {
    let thread = named(&view["threads"], "id", task).ok_or("The task has no conversation")?;
    let phase = named(&view["journal"]["tasks"], "id", task).map(|task| &task["state"]["phase"]);
    let holder = &thread["session"];
    if phase == Some(&json!("running")) && *holder != json!(name) {
        return Err(format!(
            "Refused: session {holder} is working task {task}; nothing was taken from it"
        )
        .into());
    }
    Ok(thread)
}

pub(super) fn active<'a>(task: &'a Value, name: &str) -> Option<&'a Value> {
    let current = named(&task["sorties"], "id", &task["current_sortie"])?;
    (task["state"]["phase"] == "running" && current["owner"] == name).then_some(current)
}

/// A conversation that no longer names `name`: only a read that shows it may release the slot.
pub(super) fn route_left(view: &Value, thread: &str, name: &str) -> bool {
    named(&view["threads"], "id", &json!(thread)).is_some_and(|t| t["session"] != json!(name))
}

#[cfg(test)]
mod tests {
    use super::route_left;
    use serde_json::{Value, json};

    #[test]
    fn a_route_leaves_only_when_the_fresh_read_shows_another_holder() {
        let now = |session: Value| json!({"threads":[{"id":"t","session":session}]});
        assert!(route_left(&now(json!("main")), "t", "w"));
        assert!(route_left(&now(json!(null)), "t", "w"));
        assert!(!route_left(&now(json!("w")), "t", "w"));
        assert!(
            !route_left(&json!({}), "t", "w"),
            "an unreadable view keeps the slot"
        );
    }
}
