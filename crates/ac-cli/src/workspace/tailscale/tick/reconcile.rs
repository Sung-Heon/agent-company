use crate::workspace::tailscale::{
    AclEffect, Effect, Result, api,
    plan::{
        Action, Candidate, MAX_ATTEMPTS, NewQuestion, PlanStatus, VAULT_RECIPE, key, repair_hint,
    },
    policy,
};
use std::time::Duration;

pub(super) const IDLE_DELAY: Duration = Duration::from_secs(60);

pub(in crate::workspace::tailscale) fn retry_or_fail(attempts: u32, message: String) -> Action {
    let next = attempts + 1;
    if next >= MAX_ATTEMPTS {
        Action::Set {
            status: PlanStatus::Failed,
            attempts: next,
            comment: Some(format!(
                "Tailscale API 결과를 확인하지 못했습니다 ({message}). 이전 갱신이 적용됐을 수 있으니 Tailscale 정책을 확인한 뒤 다시 요청해 주세요."
            )),
        }
    } else {
        Action::Retry { attempts: next }
    }
}

pub(super) fn conflict_action(
    candidate: &Candidate,
    acl: &api::Acl,
    source: &str,
    service: &str,
    port: u16,
) -> Result<Action> {
    fresh_action(
        candidate,
        acl,
        source,
        service,
        port,
        "다른 변경이 먼저 적용되어 정책을 덮어쓰지 않았습니다. 새 변경을 계산해 새 결정 `{question}`를 열었습니다.",
    )
}

pub(super) fn fresh_action(
    candidate: &Candidate,
    acl: &api::Acl,
    source: &str,
    service: &str,
    port: u16,
    comment: &str,
) -> Result<Action> {
    let old = candidate.question.as_str();
    let effect = AclEffect {
        source: source.to_owned(),
        service: service.to_owned(),
        port,
        base_etag: acl.etag.clone(),
        preview: None,
    };
    let planned = policy::plan(&acl.policy, &effect)?;
    let effect = policy::bind_preview(&acl.policy, effect, &planned)?;
    Ok(followup(old, PlanStatus::Conflict, comment, effect))
}

pub(in crate::workspace::tailscale) struct PlanMessages {
    pub(super) missing_status: PlanStatus,
    pub(super) missing_comment: String,
    pub(super) refused_suffix: &'static str,
    pub(super) include_repair_hint: bool,
    pub(super) plan_error_prefix: &'static str,
    pub(super) unchanged_comment: String,
}

pub(super) struct LoadedPlan {
    pub(super) token: String,
    pub(super) acl: api::Acl,
    pub(super) effect: AclEffect,
    pub(super) planned: policy::Planned,
}

pub(in crate::workspace::tailscale) fn acl_messages(
    source: &str,
    service: &str,
    port: u16,
) -> PlanMessages {
    PlanMessages {
        missing_status: PlanStatus::Failed,
        missing_comment: format!(
            "볼트에 Tailscale OAuth 자격 증명이 없어 변경하지 않았습니다.\n\n{}",
            repair_hint()
        ),
        refused_suffix: "정책을 바꾸지 않았습니다.",
        include_repair_hint: true,
        plan_error_prefix: "Tailscale 정책을 해석하지 못해 변경하지 않았습니다",
        unchanged_comment: format!(
            "Tailscale 접근 규칙 `{source}` → `{service}` `tcp:{port}`은 이미 적용되어 있습니다."
        ),
    }
}

pub(in crate::workspace::tailscale) fn setup_messages(
    source: &str,
    service: &str,
    port: u16,
) -> PlanMessages {
    PlanMessages {
        missing_status: PlanStatus::VaultMissing,
        missing_comment: format!(
            "볼트에 OAuth 자격 증명이 아직 없습니다. 아래를 실행한 뒤 `ac tailscale acl propose`를 다시 실행하세요.\n\n```sh\n{VAULT_RECIPE}\n```"
        ),
        ..acl_messages(source, service, port)
    }
}

pub(in crate::workspace::tailscale) fn reconcile_messages(
    source: &str,
    service: &str,
    port: u16,
) -> PlanMessages {
    PlanMessages {
        missing_status: PlanStatus::Failed,
        missing_comment: format!(
            "볼트에 Tailscale OAuth 자격 증명이 없어 이전 승인 결과를 확인하지 못했습니다. 정책은 바꾸지 않았습니다.\n\n{}",
            repair_hint()
        ),
        refused_suffix: "이전 승인 결과를 확인할 수 없어 정책을 바꾸지 않았습니다.",
        include_repair_hint: false,
        plan_error_prefix: "Tailscale 정책을 해석하지 못해 이전 승인 결과를 확인할 수 없었고, 정책을 바꾸지 않았습니다",
        unchanged_comment: format!(
            "이전에 승인한 Tailscale 접근 규칙 `{source}` → `{service}` `tcp:{port}`이 적용된 것을 확인했습니다."
        ),
    }
}

pub(in crate::workspace::tailscale) fn map_load_error(
    attempts: u32,
    error: api::LoadError,
    messages: &PlanMessages,
) -> Action {
    match error {
        api::LoadError::MissingCredentials => Action::Set {
            status: messages.missing_status,
            attempts,
            comment: Some(messages.missing_comment.clone()),
        },
        api::LoadError::Refused(message) => Action::Set {
            status: PlanStatus::Failed,
            attempts,
            comment: Some(if messages.include_repair_hint {
                format!(
                    "{message}; {}\n\n{}",
                    messages.refused_suffix,
                    repair_hint()
                )
            } else {
                format!("{message}; {}", messages.refused_suffix)
            }),
        },
        api::LoadError::Uncertain(message) => retry_or_fail(attempts, message),
    }
}

pub(in crate::workspace::tailscale) fn map_failure(
    attempts: u32,
    failure: api::Failure,
    messages: &PlanMessages,
) -> Action {
    map_load_error(attempts, failure.into(), messages)
}

pub(in crate::workspace::tailscale) fn plan_acl(
    attempts: u32,
    acl: &api::Acl,
    effect: &AclEffect,
    messages: &PlanMessages,
) -> std::result::Result<policy::Planned, Action> {
    let planned = match policy::plan(&acl.policy, effect) {
        Ok(planned) => planned,
        Err(error) => {
            return Err(Action::Set {
                status: PlanStatus::Failed,
                attempts,
                comment: Some(format!("{}: {error}", messages.plan_error_prefix)),
            });
        }
    };
    if !planned.changed {
        return Err(Action::Set {
            status: PlanStatus::Applied,
            attempts,
            comment: Some(messages.unchanged_comment.clone()),
        });
    }
    Ok(planned)
}

pub(super) fn load_and_plan(
    attempts: u32,
    messages: &PlanMessages,
    make_effect: impl FnOnce(&str) -> AclEffect,
) -> Result<std::result::Result<LoadedPlan, Action>> {
    let loaded = match api::load_acl()? {
        Ok(loaded) => loaded,
        Err(error) => return Ok(Err(map_load_error(attempts, error, messages))),
    };
    let effect = make_effect(&loaded.acl.etag);
    let planned = match plan_acl(attempts, &loaded.acl, &effect, messages) {
        Ok(planned) => planned,
        Err(action) => return Ok(Err(action)),
    };
    Ok(Ok(LoadedPlan {
        token: loaded.token,
        acl: loaded.acl,
        effect,
        planned,
    }))
}

pub(super) fn fetch_and_plan(
    attempts: u32,
    token: &str,
    effect: &AclEffect,
    messages: &PlanMessages,
) -> std::result::Result<api::Acl, Action> {
    let acl = match api::get_acl(token) {
        Ok(acl) => acl,
        Err(failure) => return Err(map_failure(attempts, failure, messages)),
    };
    plan_acl(attempts, &acl, effect, messages)?;
    Ok(acl)
}

pub(super) fn reconcile_legacy(candidate: &Candidate, effect: &AclEffect) -> Result<Action> {
    let messages = reconcile_messages(&effect.source, &effect.service, effect.port);
    let LoadedPlan { acl, .. } =
        match load_and_plan(candidate.plan.attempts, &messages, |_| effect.clone())? {
            Ok(loaded) => loaded,
            Err(action) => return Ok(action),
        };
    fresh_action(
        candidate,
        &acl,
        &effect.source,
        &effect.service,
        effect.port,
        "이전 승인 결과를 확인하지 못했고 규칙은 아직 적용되지 않았습니다. 다시 쓰지 않고 현재 정책으로 새 미리보기 `{question}`를 열었습니다.",
    )
}

pub(super) fn followup(
    question: &str,
    status: PlanStatus,
    comment: &str,
    effect: AclEffect,
) -> Action {
    let preview = effect.preview.as_ref().expect("bound ACL preview");
    let new_key = key(
        "ts-acl",
        &[
            question,
            &effect.base_etag,
            &effect.source,
            &effect.service,
            &effect.port.to_string(),
        ],
    );
    Action::Followup {
        status,
        comment: comment.replace("{question}", &new_key),
        question: Box::new(NewQuestion {
            key: new_key,
            body: preview.summary.clone(),
            grounds: policy::grounds(&preview.diff),
            effect: Effect::Acl(effect),
        }),
    }
}
