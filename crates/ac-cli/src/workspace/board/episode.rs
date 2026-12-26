use super::Result;
use crate::workspace::types::Idle;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

#[derive(Default, serde::Deserialize, serde::Serialize)]
pub(in crate::workspace) struct Episode {
    pub finished: u64,
    pub stage: Option<Idle>,
}

fn prefix(sortie: &str) -> String {
    format!("worker-idle-{}-", crate::storage::digest(sortie.as_bytes()))
}

impl Episode {
    // The latest native completion wins, even if an older read arrived later.
    // On a tie the controller only admits forward transitions. A quota closes it.
    fn latest(
        db: &Connection,
        task: &str,
        sortie: &str,
    ) -> Result<Option<(String, u64, Option<String>)>> {
        Ok(db.query_row(
            "SELECT key, COALESCE(json_extract(request,'$.command.worker_idle.finished_at'),
                             json_extract(request,'$.command.worker_limit.finished_at')) AS finished,
                    json_extract(request,'$.command.worker_idle.stage')
             FROM workspace_requests
             WHERE key IN (
               SELECT key FROM workspace_requests WHERE key GLOB ?1
               UNION ALL
               SELECT id FROM workspace_comments WHERE thread=?2 AND id GLOB 'worker-limit-*'
                 AND json_extract(source,'$.kind')='wait_notice'
             ) AND json_extract(request,'$.command.sortie')=?3
               AND json_extract(request,'$.command.task')=?2 AND typeof(finished)='integer' AND finished>0
               AND EXISTS (SELECT 1 FROM workspace_threads t JOIN workspace_grants g ON g.session=t.session
                 WHERE t.id=?2 AND t.session=json_extract(request,'$.actor')
                   AND g.revoked_at IS NULL AND g.id=t.session||'-grant')
             ORDER BY finished DESC, sequence DESC LIMIT 1",
            [&format!("{}*", prefix(sortie)), task, sortie],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.unsigned_abs(), r.get(2)?))
        ).optional()?)
    }

    pub(in crate::workspace) fn last(db: &Connection, task: &str, sortie: &str) -> Result<Self> {
        let Some((_, finished, mark)) = Self::latest(db, task, sortie)? else {
            return Ok(Self::default());
        };
        let stage = match mark {
            Some(s) => serde_json::from_value(Value::String(s))?,
            None => Idle::Closed,
        };
        Ok(Self {
            finished,
            stage: Some(stage),
        })
    }

    pub(in crate::workspace) fn current(
        db: &Connection,
        task: &str,
        sortie: &str,
    ) -> Result<Option<String>> {
        let last = Self::last(db, task, sortie)?;
        Ok((last.stage == Some(Idle::Alert)).then(|| idle_key(sortie, last.finished, Idle::Alert)))
    }

    pub(in crate::workspace) fn notice(
        db: &Connection,
        task: &str,
        sortie: &str,
    ) -> Result<Option<(String, u64)>> {
        let Some((key, finished, stage)) = Self::latest(db, task, sortie)? else {
            return Ok(None);
        };
        let open = stage.is_none() || Self::current(db, task, sortie)?.is_some();
        Ok(open.then_some((key, finished)))
    }
}

pub(in crate::workspace) fn idle_key(sortie: &str, finished: u64, stage: Idle) -> String {
    // 12 + 64 + 1 + at most 16 hex digits + 2 fits the 96-byte request key.
    let tag = match stage {
        Idle::Observed => "o",
        Idle::Alert => "a",
        Idle::Closed => "c",
    };
    format!("{}{finished:x}-{tag}", prefix(sortie))
}
