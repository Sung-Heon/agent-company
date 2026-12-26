pub use super::exit_summary::exit_summary;
use super::{
    Result, client, fresh, slots,
    view::{named, route_left},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tag(prefix: &str) -> String {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}-{}-{}", prefix, std::process::id(), nanos, seq)
}

/// Every standing row of one reporter comes from the same observe, including
/// what remains after partial retractions. Never send an unguarded clear.
pub(super) fn retract(endpoint: &str, starter: &Path, rows: &[&Value], seconds: u64) {
    let Some(sequence) = rows.first().and_then(|row| row["report_sequence"].as_u64()) else {
        return;
    };
    if rows.iter().any(|row| row["report_sequence"] != sequence) {
        return;
    }
    let subjects: Vec<_> = rows.iter().map(|row| &row["subject"]).collect();
    let request = json!({"key":tag("worker-clear"), "command":{
        "operation":"retract", "subjects":subjects, "report_sequence":sequence
    }});
    let _ = client::json_call_timed(endpoint, starter, "commands", Some(&request), seconds);
}

/// The three board subjects that name one worker, by suffix; builders and the sweep share them.
pub(super) const SUFFIXES: [&str; 3] = [OWNERLESS, EXIT, LIVE];
const OWNERLESS: &str = " ownerless change";
const EXIT: &str = " exit blocked";
const LIVE: &str = " live agent in slot";
pub(super) const LIMIT_SUFFIX: &str = " free limit";

pub(super) struct Reporter<'a> {
    pub endpoint: &'a str,
    pub key: &'a Path,
    pub name: &'a str,
    pub acting: Option<&'a str>,
    pub view: &'a Value,
    pub token: &'a str,
}

impl Reporter<'_> {
    /// A still-held claim can clear only its own exact warnings.
    pub(super) fn clear(&self, suffixes: &[&str]) {
        let mut rows: Vec<_> = suffixes
            .iter()
            .filter_map(|suffix| fresh::row(self.view, self.acting, &subject(self.name, suffix)))
            .collect();
        if rows.is_empty() || self.token.is_empty() || self.acting.is_none() {
            return;
        }
        let Ok(stamp) = slots::with_claim(self.token, |id| stamp(id, self.token)) else {
            return;
        };
        rows.retain(|row| row["summary"].as_str().is_some_and(|s| s.ends_with(&stamp)));
        retract(self.endpoint, self.key, &rows, 8);
    }

    fn show(&self, suffix: &str, summary: &str) -> Result<()> {
        let subject = subject(self.name, suffix);
        let stamp = slots::with_claim(self.token, |id| stamp(id, self.token))?;
        let summary = fit(summary, &stamp);
        if fresh::fresh_row(self.view, self.acting, &subject, &summary) {
            return Ok(());
        }
        let version = self
            .view
            .get("own_report_sequence")
            .ok_or("Update the controller before editing a reading")?;
        let reporter = self.view["actor"]
            .as_str()
            .ok_or("Missing reporting session")?;
        if self.acting != Some(reporter) {
            return Err("The reporting session changed".into());
        }
        let present = fresh::row(self.view, self.acting, &subject).is_some();
        let key = tag(&suffix.trim().replace(' ', "-"));
        let request = json!({"key":format!("{}-{key}",self.name), "command":{
            "operation":"observe","valid_seconds":3600,
            "edit_reading":{"reporter":reporter,"report_sequence":version,"present":present},
            "readings":[{"subject":subject,"level":"attention","summary":summary}]
        }});
        client::json_call(self.endpoint, self.key, "commands", Some(&request))?;
        Ok(())
    }

    pub(super) fn ownerless(&self, tree: &Path) -> Result<()> {
        self.show(OWNERLESS, &dirty_summary(self.name, tree)?)
    }

    pub(super) fn live_agent(&self, pane: &str, agent: &str) -> String {
        let summary = format!(
            "Worker {} live agent in slot: pane {pane} still runs {agent}. Ask the pane owner to finish or exit, then run ac worker pass.",
            self.name
        );
        let _ = self.show(LIVE, &summary);
        summary
    }

    pub(super) fn limit_stop(&self, summary: &str) -> Result<()> {
        self.show(LIMIT_SUFFIX, summary)
    }

    pub(super) fn exit_refused(&self, files: &Path, pane: &str, reason: &str) -> Option<String> {
        let step = slots::with_claim(self.token, |_| {
            let counter_file = files.join("exit-refusals");
            let previous: Value = fs::read(&counter_file)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let step = super::generated::exit_refusal(
                &previous["reason"].as_str().map(str::to_owned),
                previous["count"].as_u64(),
                reason,
            );
            let _ = fs::write(
                counter_file,
                json!({"reason": reason, "count": step.count}).to_string(),
            );
            step
        })
        .ok()?;
        if !step.blocked {
            self.clear(&[EXIT]);
            return None;
        }
        let summary = exit_summary(self.name, pane, reason);
        let _ = self.show(EXIT, &summary);
        Some(summary)
    }

    pub(super) fn exit_accepted(&self, files: &Path) {
        let counter = files.join("exit-refusals");
        if counter.exists() {
            let _ = slots::with_claim(self.token, |_| fs::remove_file(counter));
        }
        // A previous clear may have raced a newer report, even with no counter left.
        self.clear(&[EXIT]);
    }
}

pub(super) fn subject(name: &str, suffix: &str) -> String {
    format!("Worker {name}{suffix}")
}

/// The claim stamp on a worker board row's summary. A row is only ours when
/// its summary ends with ` claim:{inventory}:{slot}.{generation}` for the
/// exact slot claim that emitted it; the sweep compares that stamp.
pub(crate) fn stamp(inventory: &str, token: &str) -> String {
    format!(" claim:{inventory}:{token}")
}

/// Reserve room for the complete stamp inside the 300-character limit.
fn fit(summary: &str, stamp: &str) -> String {
    let keep = 300usize.saturating_sub(stamp.chars().count());
    let mut base: String = summary.chars().take(keep).collect();
    base.push_str(stamp);
    base
}

/// The trailing stamp of a summary, if any: `(inventory, slot, generation)`.
/// Only the exact trailing suffix counts, so marker-like text inside a
/// changed file's path never proves the row's claim.
pub(crate) fn stamped(summary: &str) -> Option<(String, usize, u64)> {
    let rest = summary.rsplit_once(" claim:").map(|(_, tail)| tail)?;
    let (inventory, token) = rest.split_once(':')?;
    let (slot, generation) = slots::parse_token(token)?;
    if inventory.is_empty() {
        return None;
    }
    Some((inventory.to_owned(), slot, generation))
}

pub fn dirty_summary(name: &str, tree: &Path) -> Result<String> {
    let count = slots::uncommitted_count(tree)?;
    Ok(format!(
        "Worker {name} ended with {count} uncommitted changes in its slot"
    ))
}

pub(crate) fn clear_limit_stop(endpoint: &str, key: &Path, name: &str, view: &Value) -> Result<()> {
    let subject = subject(name, LIMIT_SUFFIX);
    let Some(row) = fresh::row(view, Some(name), &subject) else {
        return Ok(());
    };
    let sequence = row["report_sequence"]
        .as_u64()
        .ok_or("The worker reading has no report sequence")?;
    retract_limit(endpoint, key, name, sequence)
}

pub(crate) fn limit_sequence(tx: &rusqlite::Transaction<'_>, name: &str) -> Result<Option<u64>> {
    if !tx
        .prepare("SELECT 1 FROM workspace_readings WHERE source=?1 AND subject=?2")?
        .exists([name, &subject(name, LIMIT_SUFFIX)])?
    {
        return Ok(None);
    }
    let sequence = crate::readings::report_sequence(tx, name)?
        .ok_or("The worker reading has no report sequence")?;
    Ok(Some(sequence))
}

pub(crate) fn retract_limit(endpoint: &str, key: &Path, name: &str, sequence: u64) -> Result<()> {
    let subject = subject(name, LIMIT_SUFFIX);
    let request = json!({"key":tag("limit-clear"), "command":{
        "operation":"retract","subjects":[subject],"report_sequence":sequence
    }});
    client::json_call(endpoint, key, "commands", Some(&request))?;
    Ok(())
}

/// After revocation, read again to include any last report. A handover
/// after that read makes the revision stale, so the worker cannot reset its successor.
pub(super) fn return_to_ready(
    endpoint: &str,
    starter: &Path,
    name: &str,
    id: &Value,
) -> Result<()> {
    let mine = client::worker_rows(name, id.as_str().unwrap_or_default());
    let view = client::json_call(endpoint, starter, &mine, None)?;
    let Some(task) = named(&view["journal"]["tasks"], "id", id) else {
        return Ok(());
    };
    let current = &task["current_sortie"];
    if !matches!(task["state"]["phase"].as_str(), Some("running" | "waiting"))
        || !current.is_string()
        || !named(&task["sorties"], "id", current).is_some_and(|s| s["owner"] == name)
        || named(&task["reports"], "sortie", current).is_some()
    {
        return Ok(());
    }
    let thread = named(&view["threads"], "id", id).ok_or("Missing task thread")?;
    let revision = task["revisions"]
        .as_array()
        .and_then(|r| r.last())
        .ok_or("Missing task revision")?;
    let command = json!({"operation":"revise","task":task["id"],"expected":thread["basis"]["task"]["expected"],"title":revision["title"],"requirements":revision["requirements"],"consumer":revision["consumer"],"reason":"The worker session ended; returning the task to ready"});
    client::json_call(
        endpoint,
        starter,
        "commands",
        Some(&json!({"key": format!("{name}-revise-to-ready"), "command": command})),
    )?;
    Ok(())
}

/// A route that moved before this read is someone else's and is left alone.
pub(super) fn return_threads(endpoint: &str, key: &Path, name: &str, view: &Value) -> Result<()> {
    for thread in view["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|thread| thread["session"] == name)
    {
        let thread_id = thread["id"]
            .as_str()
            .ok_or("Conversation has no identity")?;
        let generation = thread["generation"]
            .as_u64()
            .ok_or("Conversation has no generation")?;
        let command = json!({"operation":"return_thread","thread":thread_id,"generation":generation,"session":name});
        let digest = crate::storage::digest(thread_id.as_bytes());
        let request = json!({"key":format!("{name}-return-{}-{generation}", &digest[..16]),"acting":null,"command":command});
        // A moved route releases the slot; a route still ours, or one that cannot be read, keeps it.
        if let Err(error) = client::acting_call(endpoint, key, None, "commands", Some(&request)) {
            let route = client::worker_rows(name, thread_id);
            let current = client::json_call(endpoint, key, &route, None);
            if !current.is_ok_and(|now| route_left(&now, thread_id, name)) {
                return Err(error);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_stamp_round_trips_and_fit_stays_at_300() {
        use super::{fit, stamp, stamped};
        assert_eq!(stamp("ab12", "2.7"), " claim:ab12:2.7");
        assert_eq!(
            stamped("blocked claim:ab12:2.7"),
            Some(("ab12".to_owned(), 2, 7))
        );
        assert_eq!(stamped("blocked"), None);
        let long = "x".repeat(400);
        let fitted = fit(&long, " claim:ab12:2.7");
        assert_eq!(fitted.chars().count(), 300, "{fitted}");
        assert_eq!(stamped(&fitted), Some(("ab12".to_owned(), 2, 7)));
        // Marker-like text inside the base never counts as the stamp.
        assert_eq!(stamped("left behind claim:ab12:2.7 later"), None);
    }

    #[test]
    fn a_conversation_someone_else_took_no_longer_holds_the_ended_worker() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("w.key");
        std::fs::write(&key, "w:secret").unwrap();
        let routed =
            |session: &str| json!({"threads":[{"id":"t","generation":3,"session":session}]});
        let returned = |now: &str| {
            let answers = vec![(422, "stale".into()), (200, routed(now).to_string())];
            let (base, _) = crate::test_http::serve(answers);
            let endpoint = format!("{base}/agent-company");
            super::return_threads(&endpoint, &key, "w", &routed("w"))
        };
        returned("main").unwrap();
        assert!(returned("w").is_err(), "a route still ours keeps the slot");
    }
}
