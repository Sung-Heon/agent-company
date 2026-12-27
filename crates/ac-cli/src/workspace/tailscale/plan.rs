use super::{Effect, Result, policy};
use crate::{
    journal,
    workspace::{
        conversation::{self, Asked},
        generated::Asking,
        rule_decision,
        types::{Question, Request},
    },
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

pub(super) const MAX_ATTEMPTS: u32 = 3;
pub(super) const VAULT_RECIPE: &str =
    "ac vault set ac tailscale TAILSCALE_OAUTH_CLIENT_ID TAILSCALE_OAUTH_CLIENT_SECRET";

pub(super) fn repair_hint() -> String {
    format!(
        "볼트의 Tailscale OAuth 자격 증명을 확인하고 아래로 다시 넣은 뒤 `ac tailscale acl propose`를 다시 실행하세요.\n\n```sh\n{VAULT_RECIPE}\n```"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Pending,
    Retrying,
    Declined,
    Applied,
    Conflict,
    Failed,
    VaultMissing,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    pub status: PlanStatus,
    pub attempts: u32,
}

pub(super) struct Candidate {
    pub(super) question: String,
    pub(super) plan: PlanRecord,
    pub(super) effect: Option<Effect>,
    pub(super) thread: String,
    pub(super) state: Asking,
    pub(super) respondent: String,
    pub(super) body: String,
    pub(super) grounds: String,
    pub(super) approval: Option<String>,
    pub(super) recognition: Option<String>,
    pub(super) answer: Option<(String, String)>,
}

pub(super) struct NewQuestion {
    pub(super) key: String,
    pub(super) body: String,
    pub(super) grounds: String,
    pub(super) effect: Effect,
}

pub(super) enum Action {
    Set {
        status: PlanStatus,
        attempts: u32,
        comment: Option<String>,
    },
    Retry {
        attempts: u32,
    },
    Followup {
        status: PlanStatus,
        comment: String,
        question: Box<NewQuestion>,
    },
}

pub(super) fn key(prefix: &str, parts: &[&str]) -> String {
    let digest = crate::storage::digest(parts.join("\0").as_bytes());
    format!("{prefix}-{}", &digest[..24])
}

pub(in crate::workspace) fn ask(
    db: &Connection,
    request: &Request,
    at: &str,
) -> Result<serde_json::Value> {
    let rules = rule_decision::shown(db, &request.command)?;
    let asked = match conversation::ask(db, request, rules, at)? {
        Asked::Open(asked) => return Ok(serde_json::to_value(asked)?),
        Asked::New(asked) => asked,
    };
    record_plan(db, &asked)?;
    Ok(serde_json::to_value(asked)?)
}

fn record_plan(db: &Connection, asked: &Question) -> Result<()> {
    let Some(effect) = &asked.tailscale else {
        return Ok(());
    };
    policy::validate_question_effect(effect, &asked.respondent, &asked.options)?;
    policy::validate_presentation(effect, &asked.body, &asked.grounds)?;
    let plan = PlanRecord {
        effect: None,
        status: PlanStatus::Pending,
        attempts: 0,
    };
    db.execute(
        "INSERT INTO workspace_tailscale_plans(question, document) VALUES (?1, ?2)",
        rusqlite::params![asked.id, serde_json::to_string(&plan)?],
    )?;
    Ok(())
}

pub(in crate::workspace) fn record_choice(db: &Connection, question: &str) -> Result<()> {
    let stored: Question = journal::store::load(
        db,
        "SELECT document FROM workspace_questions WHERE id=?1",
        question,
    )?;
    let Some(Effect::Acl(effect)) = &stored.tailscale else {
        return Ok(());
    };
    let Some(preview) = &effect.preview else {
        return Ok(());
    };
    db.execute(
        "UPDATE workspace_questions SET document=json_set(document,'$.tailscale_approval_digest',?1) WHERE id=?2",
        rusqlite::params![preview.digest, question],
    )?;
    Ok(())
}
