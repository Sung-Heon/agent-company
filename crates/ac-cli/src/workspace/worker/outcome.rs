use super::{Result, client, generated, overlord, reclaim::named};
use crate::workspace::{
    board::episode::{Episode, idle_key},
    task_time::timestamp,
    types::{Idle, WorkerIdle, WorkerLimit},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn active<'a>(task: &'a Value, name: &str) -> Option<&'a Value> {
    let current = named(&task["sorties"], "id", &task["current_sortie"])?;
    (task["state"]["phase"] == "running" && current["owner"] == name).then_some(current)
}

pub(in crate::workspace) fn notice_key(limit: &WorkerLimit, sortie: &str) -> String {
    let episode = generated::limit_episode(sortie, &limit.kind, limit.after_seq);
    format!(
        "worker-limit-{}",
        crate::storage::digest(episode.as_bytes())
    )
}

pub(in crate::workspace) fn qualifies(
    limit: &WorkerLimit,
    taken: &str,
    standing: generated::Standing,
    assigned: bool,
    same: bool,
) -> bool {
    millis(taken).is_some_and(|start| {
        generated::limit_alert(
            standing,
            assigned,
            same,
            &limit.kind,
            start,
            limit.failed_at,
            limit.finished_at,
        )
    })
}

pub(in crate::workspace) fn millis(text: &str) -> Option<u64> {
    (timestamp(text)?.unix_timestamp_nanos() / 1_000_000)
        .try_into()
        .ok()
}

pub(in crate::workspace) fn admits(
    last: &Episode,
    idle: &WorkerIdle,
    taken: &str,
    now: u64,
) -> bool {
    generated::advance(
        last.finished,
        idle.finished_at,
        last.stage.unwrap_or(Idle::Closed),
        idle.stage,
    ) && millis(taken).is_some_and(|t| generated::idle_time(t, idle.finished_at, now, idle.stage))
}

pub(super) fn limit_notices(db: &Connection, task: &str) -> Result<Value> {
    let mut ids = db.prepare(
        "SELECT id FROM workspace_comments WHERE thread=?1 AND id GLOB 'worker-limit-*' ORDER BY sequence",
    )?;
    let rows = ids
        .query_map([task], |row| Ok(json!({"id": row.get::<_, String>(0)?})))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

pub(super) fn rested(p: &overlord::Pane) -> bool {
    p.state == "idle" && p.pending_questions == 0 && p.task["finished_at"].is_u64()
}

pub(super) struct Check<'a> {
    pub(super) record: &'a Value,
    pub(super) agent: Option<&'a overlord::Pane>,
    pub(super) facts: &'a generated::Facts,
    pub(super) assigned: bool,
    pub(super) registered: Option<&'a str>,
    pub(super) sortie: &'a Value,
    pub(super) comments: &'a Value,
    pub(super) last: Option<Episode>,
    pub(super) name: &'a str,
    pub(super) token: &'a str,
    pub(super) files: &'a std::path::Path,
    pub(super) tree: &'a std::path::Path,
}

struct Sample {
    request: Value,
    confirm: Option<WorkerIdle>,
}

pub(super) fn limit(pane: &overlord::Pane) -> Option<WorkerLimit> {
    let terminal = &pane.task["terminal"];
    Some(WorkerLimit {
        kind: terminal["kind"].as_str()?.to_owned(),
        after_seq: terminal["after_seq"].as_u64()?,
        failed_at: terminal["failed_at"].as_u64()?,
        finished_at: pane.task["finished_at"].as_u64()?,
        retry_after_ms: terminal["retry_after_ms"].as_u64(),
        provider_session: pane.session_id.clone()?,
    })
}

impl Check<'_> {
    fn sample(&self, pane: &overlord::Pane, first: bool) -> Option<Sample> {
        let standing = generated::stand(&generated::Facts {
            rested: rested(pane),
            ..*self.facts
        });
        let provider = pane.session_id.as_deref()?;
        let same = self.record["agent"] == pane.agent && self.registered == Some(provider);
        if !generated::observable(standing, self.assigned, same) {
            return None;
        }
        let sortie = self.sortie["id"].as_str()?;
        let taken = self.sortie["recorded_at"].as_str()?;
        let mut command = json!({
            "operation":"wait","task":self.record["task"],
            "expected":self.sortie["basis"],"sortie":sortie,
            "uncertain":true,"reason":"","resume_when":""
        });
        let sample = |key: String, command: Value, confirm| {
            Some(Sample {
                request: json!({"key":key,"command":command}),
                confirm,
            })
        };
        let limit = limit(pane).filter(|l| {
            pane.agent == "opencode" && qualifies(l, taken, standing, self.assigned, same)
        });
        if let Some(ref notice) = limit {
            let id = notice_key(notice, sortie);
            if named(self.comments, "id", &json!(id)).is_none() {
                command["worker_limit"] = json!(notice);
                return sample(id, command, None);
            }
        }
        // Peers connected to an older controller keep the existing limit protocol.
        let last = self.last.as_ref()?;
        // A repeated limit covers this completion even when it has no new notice.
        let now = u64::try_from(time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
            .ok()?;
        let working = pane.state == "working";
        let finished_at = match &pane.task["finished_at"] {
            Value::Null if working => last.finished,
            at => at.as_u64()?,
        };
        let slot = self.slot(pane, now);
        let desired = generated::observation(
            standing,
            working,
            limit.is_some(),
            generated::idle_time(millis(taken)?, finished_at, now, Idle::Alert),
            slot.as_ref().is_some_and(|s| s.quiet(now)),
            slot.as_ref().is_some_and(|s| s.moved_recently(now)),
            last.finished == finished_at && last.stage == Some(Idle::Alert),
        );
        let idle = WorkerIdle {
            provider_session: provider.to_owned(),
            finished_at,
            stage: generated::first_stage(last.finished, finished_at, desired, first && working),
        };
        if !admits(last, &idle, taken, now) {
            return None;
        }
        command["worker_idle"] = json!(idle);
        let confirm = first && (working || desired == Idle::Alert);
        sample(
            idle_key(sortie, idle.finished_at, idle.stage),
            command,
            confirm.then_some(idle),
        )
    }

    fn slot(&self, pane: &overlord::Pane, now: u64) -> Option<super::progress::State> {
        let claim = super::progress::pane_claim(
            self.token,
            self.tree,
            self.files,
            self.record,
            Some(pane),
            self.sortie["id"].as_str().map(str::to_owned),
            now,
        );
        super::progress::observe(&claim, None, now).ok()
    }

    fn current_limit(&self, pane: &overlord::Pane) -> Option<WorkerLimit> {
        let standing = generated::stand(&generated::Facts {
            rested: rested(pane),
            ..*self.facts
        });
        let provider = pane.session_id.as_deref()?;
        let same = self.record["agent"] == pane.agent && self.registered == Some(provider);
        let limit = limit(pane)?;
        if self.sortie["id"].is_null() {
            return (pane.agent == "opencode"
                && standing == generated::Standing::Finished
                && self.assigned
                && same)
                .then_some(limit);
        }
        let taken = self.sortie["recorded_at"].as_str()?;
        (pane.agent == "opencode" && qualifies(&limit, taken, standing, self.assigned, same))
            .then_some(limit)
    }

    pub fn sync(mut self, base: &str, endpoint: &str, key: &Path) -> Result<Option<String>> {
        let context = super::limit_recovery::Context {
            name: self.name,
            token: self.token,
            files: self.files,
            endpoint,
            base,
            key,
        };
        let Some(p) = self.agent else {
            super::limit_recovery::cleanup(&context);
            return Ok(None);
        };
        let limit = self.current_limit(p);
        let note = super::limit_recovery::observe(&context, self.record, self.sortie, p, limit);
        if self.sortie["id"].is_null() {
            return Ok(note);
        }
        let Some(sample) = self.sample(p, true) else {
            return Ok(note);
        };
        let send = |request: &Value| {
            client::json_call_timed(endpoint, key, "commands", Some(request), 8).map(|_| ())
        };
        let Some(candidate) = sample.confirm else {
            send(&sample.request)?;
            return Ok(note);
        };
        if candidate.stage == Idle::Observed {
            send(&sample.request)?;
            self.last = Some(Episode {
                finished: candidate.finished_at,
                stage: Some(Idle::Observed),
            });
        }
        let panes = overlord::sessions(base)?;
        let confirmed = panes.iter().find(|q| {
            !q.state_approx
                && q.agent == p.agent
                && q.pane == p.pane
                && q.pid == p.pid
                && q.started == p.started
                && q.cwd == p.cwd
                && q.session_id == p.session_id
        });
        if let Some(current) = confirmed.and_then(|q| self.sample(q, false)) {
            send(&current.request)?;
        }
        Ok(note)
    }
}
