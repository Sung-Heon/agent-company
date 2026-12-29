use super::{Result, main_history};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Serialize)]
pub struct Handover {
    pub id: String,
    pub thread: String,
    pub body: String,
    pub digest: String,
    pub recorded_at: String,
    pub origin: &'static str,
}

pub(super) fn project(
    db: &Connection,
    viewer: Option<&str>,
    main: Option<&str>,
) -> Result<Vec<Handover>> {
    let Some(main) = main.filter(|main| viewer == Some(*main)) else {
        return Ok(Vec::new());
    };
    main_history::ensure_binds(db)?;
    let Some((from, session)) = db
        .query_row(
            "SELECT sequence,session FROM main_binds ORDER BY sequence DESC LIMIT 1 OFFSET 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(Vec::new());
    };
    let (until, current): (i64, String) = db.query_row(
        "SELECT sequence,session FROM main_binds ORDER BY sequence DESC LIMIT 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if current != main {
        return Ok(Vec::new());
    }
    let mut stmt = db.prepare(
        "SELECT c.id,c.thread,COALESCE(a.body,c.body),COALESCE(a.digest,c.digest),COALESCE(a.recorded_at,c.recorded_at)
         FROM workspace_comments c
         JOIN workspace_requests w ON w.key=c.id AND w.sequence>?1 AND w.sequence<?2
         LEFT JOIN workspace_amendments a ON a.sequence=(SELECT MAX(sequence) FROM workspace_amendments WHERE comment=c.id)
         WHERE c.actor=?3 AND COALESCE(json_extract(c.source,'$.kind'),'message')='handover'
           AND json_extract(c.source,'$.record.main')=1
           AND json_extract(c.source,'$.record.main_route')=1
           AND length(trim(COALESCE(a.body,c.body)))>0
         ORDER BY c.sequence",
    )?;
    let marked = stmt
        .query_map(params![from, until, session], |r| {
            Ok(Handover {
                id: r.get(0)?,
                thread: r.get(1)?,
                body: r.get(2)?,
                digest: r.get(3)?,
                recorded_at: r.get(4)?,
                origin: "marked",
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !marked.is_empty() {
        return Ok(marked);
    }
    let mut stmt = db.prepare(
        "SELECT c.id,c.thread,COALESCE(a.body,c.body),COALESCE(a.digest,c.digest),COALESCE(a.recorded_at,c.recorded_at),
                json_extract(c.source,'$.record.main_route'),w.sequence,c.sequence
         FROM workspace_comments c
         JOIN workspace_requests w ON w.key=c.id AND w.sequence>?1 AND w.sequence<?2
         LEFT JOIN workspace_amendments a ON a.sequence=(SELECT MAX(sequence) FROM workspace_amendments WHERE comment=c.id)
         WHERE c.actor=?3 AND COALESCE(json_extract(c.source,'$.kind'),'message')='message'
           AND json_extract(c.source,'$.record.main')=1
           AND json_extract(w.request,'$.command.operation')='comment'
           AND c.id NOT GLOB 'terminal-*' AND c.report IS NULL
           AND json_extract(w.request,'$.command.in_reply_to') IS NULL
           AND json_extract(w.request,'$.command.outcome') IS NULL
           AND coalesce(json_extract(w.request,'$.command.request_reply'),0)=0
           AND coalesce(json_extract(w.request,'$.command.opinion_only'),0)=0
           AND json_extract(w.request,'$.command.reply_digest') IS NULL
           AND json_extract(w.request,'$.command.reason') IS NULL
           AND length(trim(COALESCE(a.body,c.body)))>0
         ORDER BY c.sequence DESC",
    )?;
    let rows = stmt.query_map(params![from, until, session], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
        ))
    })?;
    for row in rows {
        let (
            id,
            thread,
            body,
            digest,
            recorded_at,
            recorded_route,
            request_sequence,
            comment_sequence,
        ) = row?;
        if recorded_route == Some(0) {
            continue;
        }
        if recorded_route.is_none()
            && !legacy_main_route(db, &thread, comment_sequence, request_sequence)?
        {
            continue;
        }
        return Ok(vec![Handover {
            id,
            thread,
            body,
            digest,
            recorded_at,
            origin: "last",
        }]);
    }
    Ok(Vec::new())
}

fn legacy_main_route(
    db: &Connection,
    thread: &str,
    comment_sequence: i64,
    before: i64,
) -> Result<bool> {
    let target_kind: Option<String> = db
        .query_row(
            "SELECT json_extract(target,'$.kind') FROM workspace_threads WHERE id=?1",
            [thread],
            |r| r.get(0),
        )
        .optional()?;
    let creation: Option<(i64, String)> = db
        .query_row(
            "SELECT sequence,request FROM workspace_requests
             WHERE (json_extract(request,'$.command.operation')='open' AND 'ws-'||key||'-task'=?1)
                OR (json_extract(request,'$.command.operation')='work' AND 'ws-'||key=?1)
                OR (json_extract(request,'$.command.operation')='discuss' AND 'ws-'||key||'-thread'=?1)
             ORDER BY sequence LIMIT 1",
            [thread],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (from, mut main) = match creation {
        Some((sequence, encoded)) => {
            let value: Value = serde_json::from_str(&encoded)?;
            let command = &value["command"];
            let discuss_session = command["operation"] == "discuss"
                && command["target"]["kind"].as_str() == Some("session");
            (sequence, command["session"].is_null() && !discuss_session)
        }
        None => (0, true),
    };
    let mut stmt = db.prepare(
        "SELECT sequence,request FROM workspace_requests
         WHERE sequence>?1 AND sequence<?2 AND (
             (json_extract(request,'$.command.operation') IN ('assign','return_thread')
                AND json_extract(request,'$.command.thread')=?3)
             OR (json_extract(request,'$.command.operation')='take'
                AND json_extract(request,'$.command.task')=?3)
         ) ORDER BY sequence",
    )?;
    let mut events: Vec<(i64, Option<String>)> = stmt
        .query_map(params![from, before, thread], |r| {
            Ok((r.get::<_, i64>(0)?, Some(r.get::<_, String>(1)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let returned: Vec<(String, i64, i64)> = db
        .prepare(
            "SELECT r.session,r.through_sequence,COALESCE((SELECT MIN(w.sequence)
               FROM workspace_comments c JOIN workspace_requests w ON w.key=c.id
               WHERE c.thread=r.thread AND c.sequence>r.through_sequence),0)
             FROM workspace_returns r WHERE r.thread=?1 AND r.through_sequence<?2
             ORDER BY r.through_sequence",
        )?
        .query_map(params![thread, comment_sequence], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let matched = requested_returns(db, thread, before)?;
    let mut recovered = false;
    for (session, through, sequence) in returned {
        if !matched.contains(&(session, through)) {
            recovered = true;
            events.push((sequence, None));
        }
    }
    events.sort_by_key(|(sequence, _)| *sequence);
    for (sequence, encoded) in events {
        let Some(encoded) = encoded else {
            main = true;
            continue;
        };
        let value: Value = serde_json::from_str(&encoded)?;
        match value["command"]["operation"].as_str() {
            Some("return_thread") => main = true,
            Some("assign") => {
                main = value["command"]["resume_report"].is_string()
                    && value["command"]["session"].is_null()
                    && target_kind.as_deref() != Some("session");
            }
            Some("take") if main => {
                let actor = value["actor"].as_str().unwrap_or("");
                let current: Option<String> = db
                    .query_row(
                        "SELECT session FROM main_binds WHERE sequence<?1 AND ?1<until ORDER BY sequence DESC LIMIT 1",
                        [sequence],
                        |r| r.get(0),
                    )
                    .optional()?;
                main =
                    current.as_deref() == Some(actor) && !task_was_waiting(db, thread, sequence)?;
            }
            _ => (),
        }
    }
    if recovered {
        let later: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspace_requests WHERE sequence>?2 AND (
                 (json_extract(request,'$.command.operation') IN ('assign','return_thread')
                    AND json_extract(request,'$.command.thread')=?1)
                 OR (json_extract(request,'$.command.operation')='take'
                    AND json_extract(request,'$.command.task')=?1)))",
            params![thread, before],
            |r| r.get(0),
        )?;
        if !later {
            main = db.query_row(
                "SELECT route_role IS 'main' FROM workspace_threads WHERE id=?1",
                [thread],
                |r| r.get(0),
            )?;
        }
    }
    Ok(main)
}

fn requested_returns(db: &Connection, thread: &str, before: i64) -> Result<HashSet<(String, i64)>> {
    let mut stmt = db.prepare(
        "SELECT sequence,json_extract(request,'$.command.session'),json_extract(receipt,'$.recorded_at')
         FROM workspace_requests WHERE sequence<?2
           AND json_extract(request,'$.command.operation')='return_thread'
           AND json_extract(request,'$.command.thread')=?1",
    )?;
    let rows: Vec<(i64, Option<String>, Option<String>)> = stmt
        .query_map(params![thread, before], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut matched = HashSet::new();
    for (sequence, session, at) in rows {
        let (Some(session), Some(at)) = (session, at) else {
            continue;
        };
        let through: i64 = db.query_row(
            "SELECT COALESCE(MAX(c.sequence),0) FROM workspace_comments c
             WHERE c.thread=?1 AND c.recorded_at<=?2
               AND NOT EXISTS(SELECT 1 FROM workspace_requests w
                   WHERE w.key=c.id AND w.sequence>?3)",
            params![thread, at, sequence],
            |r| r.get(0),
        )?;
        matched.insert((session, through));
    }
    Ok(matched)
}

fn task_was_waiting(db: &Connection, task: &str, before: i64) -> Result<bool> {
    let last: Option<String> = db
        .query_row(
            "SELECT json_extract(request,'$.command.operation') FROM workspace_requests
             WHERE sequence<?2 AND (
                 (json_extract(request,'$.command.operation') IN ('take','report','wait','assess','cancel','revise')
                    AND json_extract(request,'$.command.task')=?1)
                 OR (json_extract(request,'$.command.operation')='assign'
                    AND json_extract(request,'$.command.thread')=?1)
                 OR (json_extract(request,'$.command.operation')='open' AND 'ws-'||key||'-task'=?1)
                 OR (json_extract(request,'$.command.operation')='work' AND 'ws-'||key=?1)
             ) ORDER BY sequence DESC LIMIT 1",
            params![task, before],
            |r| r.get(0),
        )
        .optional()?;
    Ok(last.as_deref() == Some("wait"))
}
