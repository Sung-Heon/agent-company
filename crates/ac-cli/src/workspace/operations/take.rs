use crate::journal::{
    self, Command as JournalCommand, Expected, prerequisites,
    types::{Mission, Task},
};
use crate::workspace::{
    Result, authority, board, conversation, lifecycle, threads,
    types::{Capability, Command, Request},
    worker::selection::company_work,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::path::Path;

pub(super) fn assign_wait(
    db: &Connection,
    thread: &str,
    worker: &str,
    expected: Option<Expected>,
    report: &str,
) -> Result<()> {
    let task = threads::subject_task(db, thread)?.ok_or("A released wait needs a task")?;
    let mission: Mission = journal::store::load(
        db,
        "SELECT document FROM missions WHERE id=?1",
        &task.mission,
    )?;
    let revision = mission.current().revision;
    if task.id != thread
        || task.requirements().mission_revision != revision
        || expected != Some(task.basis(revision))
        || task.latest_report.as_deref() != Some(report)
        || !prerequisites::released(
            &task,
            prerequisites::among(&prerequisites::named(db, &task)?),
        )
    {
        return Err("The wait or its prerequisites changed; read the task again".into());
    }
    let target = format!("task:{thread}");
    if authority::find(db, worker, Some(&target), Capability::Work)?.is_none() {
        return Err("The worker needs work authority on this task".into());
    }
    check_pickup(db, thread)
}

pub(super) fn resume_pickup(
    db: &Connection,
    request: &Request,
    assigned: Option<&str>,
) -> Result<Option<bool>> {
    let Command::Take { task, .. } = &request.command else {
        return Ok(None);
    };
    let state = db
        .query_row(
            "SELECT document->>'$.state.phase', document->>'$.latest_report',
                (SELECT json_extract(request,'$.command.resume_report') FROM workspace_requests
                 WHERE json_extract(request,'$.command.operation') IN ('assign','return_thread')
                   AND json_extract(request,'$.command.thread')=?1
                   AND json_extract(request,'$.command.seat_ready')=1
                   AND json_extract(receipt,'$.result.generation')=t.generation
                 ORDER BY sequence DESC LIMIT 1)
             FROM tasks JOIN workspace_threads t ON t.id=tasks.id WHERE tasks.id=?1",
            [task],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((phase, latest, seat_wait)) = state else {
        return Ok(None);
    };
    let routed = assigned == Some(request.actor.as_str());
    if let Some(wait) = seat_wait {
        return Ok(Some(routed && phase == "waiting" && latest == Some(wait)));
    }
    if phase != "waiting" {
        return Ok(None);
    }
    Ok(Some(
        routed || company_work(&authority::grants(db)?, &request.actor),
    ))
}

pub(super) fn company_main_pickup(
    db: &Connection,
    request: &Request,
    assigned: Option<&str>,
) -> Result<bool> {
    if !matches!(request.command, Command::Take { .. }) {
        return Ok(false);
    }
    let Some(main) = lifecycle::main_session(db)? else {
        return Ok(false);
    };
    let Some(thread) = request.command.thread() else {
        return Ok(false);
    };
    let main_route: bool = db.query_row(
        "SELECT route_role IS 'main' FROM workspace_threads WHERE id=?1",
        [thread],
        |row| row.get(0),
    )?;
    Ok(main_route
        && assigned == Some(main.as_str())
        && assigned != Some(&request.actor)
        && company_work(&authority::grants(db)?, &request.actor))
}

pub(super) fn company_route_return(
    db: &Connection,
    request: &Request,
    assigned: Option<&str>,
) -> Result<bool> {
    let Command::ReturnThread { session, .. } = &request.command else {
        return Ok(false);
    };
    Ok(session == &request.actor
        && assigned == Some(request.actor.as_str())
        && company_work(&authority::grants(db)?, &request.actor))
}

pub(super) fn hold_report(db: &Connection, task: &str) -> Result<()> {
    let found: Vec<Task> =
        crate::journal::store::query(db, "SELECT document FROM tasks WHERE id=?1", [task])?;
    match found.first() {
        Some(work) if crate::journal::prerequisites::holds(work).next().is_some() => {
            refuse_undecided(db, task)
        }
        _ => Ok(()),
    }
}

fn check_pickup(db: &Connection, task: &str) -> Result<()> {
    if threads::held(db, task)? > 0 {
        return Err(format!("The conversation for {task} is on hold").into());
    }
    refuse_undecided(db, task)
}

fn refuse_undecided(db: &Connection, task: &str) -> Result<()> {
    let threads = threads::all(db)?;
    let questions = conversation::questions(db, &threads, None)?;
    let undecided =
        board::row::asks(&threads, &questions)
            .iter()
            .any(|(target, affects, state)| {
                crate::workspace::generated::undecided(task, target, affects, *state)
            });
    if undecided {
        return Err(format!(
            "A current question about {task} needs its answer before the wait resumes"
        )
        .into());
    }
    Ok(())
}

pub(super) struct Route {
    pub reroute: bool,
    pub resume: bool,
}

pub(super) fn take(
    db: &Connection,
    root: &Path,
    request: &Request,
    route: Route,
    at: &str,
    run: &dyn Fn(&str, JournalCommand) -> Result<Value>,
) -> Result<Value> {
    let Command::Take { task, expected } = &request.command else {
        return Err("A take is required".into());
    };
    crate::workspace::worker::machines::retire::check_take(db, root, &request.actor)?;
    if route.resume {
        check_pickup(db, task)?;
    }
    let claim = JournalCommand::Claim {
        task: task.clone(),
        expected: *expected,
    };
    let mut result = run("", claim)?;
    result["handoff"] = crate::workspace::worker::handoff_branch(&request.actor, task).into();
    let taken: Task =
        crate::journal::store::load(db, "SELECT document FROM tasks WHERE id=?1", task)?;
    if let Some(commit) = taken.saved_commit() {
        result["continues"] = crate::workspace::worker::continue_from(commit).into();
    }
    if route.reroute || route.resume {
        threads::route(db, task, Some(&request.actor))?;
    }
    crate::workspace::verdict_delivery::deliver_verdict(db, request, task, at, &mut result)?;
    Ok(result)
}
