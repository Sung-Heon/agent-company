use super::generated;
use crate::{
    board::episode::Episode,
    task_time::timestamp,
    types::{Idle, WorkerIdle, WorkerLimit},
};

pub fn notice_key(limit: &WorkerLimit, sortie: &str) -> String {
    let episode = generated::limit_episode(sortie, &limit.kind, limit.after_seq);
    format!(
        "worker-limit-{}",
        crate::storage::digest(episode.as_bytes())
    )
}

pub fn qualifies(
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

pub fn millis(text: &str) -> Option<u64> {
    (timestamp(text)?.unix_timestamp_nanos() / 1_000_000)
        .try_into()
        .ok()
}

pub fn admits(last: &Episode, idle: &WorkerIdle, taken: &str, now: u64) -> bool {
    generated::advance(
        last.finished,
        idle.finished_at,
        last.stage.unwrap_or(Idle::Closed),
        idle.stage,
    ) && millis(taken).is_some_and(|t| generated::idle_time(t, idle.finished_at, now, idle.stage))
}
