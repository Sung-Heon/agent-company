use super::{
    Result,
    plan::{Action, Candidate, PlanRecord, PlanStatus, ask, key},
    policy,
};
use crate::workspace::{
    messages, threads,
    types::{Command, Request},
};
use rusqlite::params;
use std::path::Path;

pub(super) fn apply_action(root: &Path, candidate: &Candidate, action: Action) -> Result<bool> {
    let path = root.join("journal.sqlite3");
    let mut db = crate::storage::database(&path)?;
    let tx = crate::journal::store::begin(&mut db)?;
    let current: String = tx.query_row(
        "SELECT document FROM workspace_tailscale_plans WHERE question=?1",
        [&candidate.question],
        |row| row.get(0),
    )?;
    let mut plan: PlanRecord = serde_json::from_str(&current)?;
    if !matches!(plan.status, PlanStatus::Pending | PlanStatus::Retrying) {
        return Ok(false);
    }
    let at = crate::journal::store::now(&tx)?;
    let mut retry = false;
    match action {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            plan.status = status;
            plan.attempts = attempts;
            tx.execute(
                "UPDATE workspace_tailscale_plans SET document=?1 WHERE question=?2",
                params![serde_json::to_string(&plan)?, candidate.question],
            )?;
            if let Some(body) = comment {
                let result_key = key("ts-comment", &[&candidate.question, &format!("{status:?}")]);
                messages::post(&tx, &result_key, &candidate.thread, &body, &at)?;
            }
        }
        Action::Retry { attempts } => {
            plan.status = PlanStatus::Retrying;
            plan.attempts = attempts;
            tx.execute(
                "UPDATE workspace_tailscale_plans SET document=?1 WHERE question=?2",
                params![serde_json::to_string(&plan)?, candidate.question],
            )?;
            retry = true;
        }
        Action::Followup {
            status,
            comment,
            question,
        } => {
            let question = *question;
            plan.status = status;
            tx.execute(
                "UPDATE workspace_tailscale_plans SET document=?1 WHERE question=?2",
                params![serde_json::to_string(&plan)?, candidate.question],
            )?;
            let result_key = key(
                "ts-comment",
                &[&candidate.question, &format!("{status:?}"), &question.key],
            );
            messages::post(&tx, &result_key, &candidate.thread, &comment, &at)?;
            let basis = threads::basis(&tx, &candidate.thread)?;
            let command = Command::Question {
                thread: candidate.thread.clone(),
                basis,
                body: question.body,
                options: vec![policy::APPROVE.into(), policy::LATER.into()],
                respondent: "commander".into(),
                affects: vec![],
                supersedes: None,
                about: None,
                grounds: Some(question.grounds),
                images: None,
                evidence_html: None,
                tailscale: Some(question.effect),
            };
            let request = Request {
                key: question.key,
                actor: "controller".into(),
                acting: None,
                command,
            };
            let before = super::super::push::outbox::start(&tx, root, &request.command);
            ask(&tx, &request, &at)?;
            super::super::push::outbox::finish(&tx, root, before, &at);
        }
    }
    tx.commit()?;
    Ok(retry)
}
