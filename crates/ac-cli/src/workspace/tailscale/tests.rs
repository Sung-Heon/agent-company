use super::{
    AclEffect, Effect, api,
    plan::{Action, MAX_ATTEMPTS, PlanStatus, VAULT_RECIPE, repair_hint},
    policy::{self, APPROVE, DONE, LATER},
    tick,
};
use serde_json::json;
use std::{
    env, fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn effect() -> AclEffect {
    AclEffect {
        source: "tag:grokbot".into(),
        service: "svc:ac".into(),
        port: 10000,
        base_etag: "\"v1\"".into(),
        preview: None,
    }
}

#[test]
fn policy_plan_adds_one_service_grant_and_preserves_existing_policy() {
    let base = json!({
        "acls": [{"action":"accept","src":["tag:grokbot"],"dst":["100.64.0.1:10000"]}],
        "tagOwners": {"tag:grokbot": ["autogroup:admin"]},
        "groups": {"group:ops": ["member"]}
    });
    let planned = policy::plan(&base, &effect()).unwrap();
    assert!(planned.changed);
    assert_eq!(planned.policy["acls"], base["acls"]);
    assert_eq!(planned.policy["tagOwners"], base["tagOwners"]);
    assert_eq!(planned.policy["groups"], base["groups"]);
    assert_eq!(
        planned.policy["grants"],
        json!([{"src":["tag:grokbot"],"dst":["svc:ac"],"ip":["tcp:10000"]}])
    );
    assert!(planned.diff.contains("+\"svc:ac\"") || planned.diff.contains("svc:ac"));
    assert!(planned.diff.contains("tcp:10000"));
    let again = policy::plan(&planned.policy, &effect()).unwrap();
    assert!(!again.changed);
    assert_eq!(again.policy, planned.policy);
}

#[test]
fn policy_plan_refuses_malformed_grants_and_bad_service_names() {
    let malformed = json!({"grants": "not-an-array"});
    assert!(policy::plan(&malformed, &effect()).is_err());
    let mut bad = effect();
    bad.service = "device".into();
    assert!(policy::plan(&json!({}), &bad).is_err());
    bad.service = "100.64.0.1".into();
    assert!(policy::plan(&json!({}), &bad).is_err());
    bad.service = "svc:Bad_Name".into();
    assert!(policy::plan(&json!({}), &bad).is_err());
}

fn setup() -> Effect {
    Effect::Setup(super::SetupEffect {
        source: "tag:grokbot".into(),
        service: "svc:ac".into(),
        port: 10000,
    })
}

#[test]
fn question_effects_require_the_commander_and_exact_approval_option() {
    let acl = Effect::Acl(effect());
    assert!(policy::validate_presentation(&acl, "Apply?", "").is_err());
    for (effect, respondent, options, accepted) in [
        (&acl, "commander", &[APPROVE, LATER][..], true),
        (&acl, "worker-a", &[APPROVE, LATER], false),
        (&acl, "commander", &[LATER], false),
        (&setup(), "commander", &[DONE], true),
        (&setup(), "commander", &[APPROVE], false),
    ] {
        let options: Vec<_> = options.iter().map(|one| one.to_string()).collect();
        let judged = policy::validate_question_effect(effect, respondent, &options);
        assert_eq!(judged.is_ok(), accepted, "{respondent} {options:?}");
    }
}

#[test]
fn commander_approval_accepts_direct_and_recognized_exact_choices_only() {
    let acl = Effect::Acl(effect());
    for (effect, respondent, actor, recognized, body, approved) in [
        (&acl, "commander", "commander", None, " 적용 \n", true),
        (
            &acl,
            "commander",
            "commander",
            Some(APPROVE),
            "적용해 주세요",
            true,
        ),
        (&acl, "commander", "main", None, APPROVE, false),
        (&acl, "commander", "worker-a", None, APPROVE, false),
        (&acl, "worker-a", "commander", None, APPROVE, false),
        (&acl, "commander", "commander", None, LATER, false),
        (&acl, "commander", "commander", Some("설치"), "설치", false),
        (&setup(), "commander", "commander", None, DONE, true),
        (&setup(), "commander", "commander", None, APPROVE, false),
    ] {
        assert_eq!(
            policy::approved_choice(effect, respondent, actor, recognized, body),
            approved,
            "{respondent} {actor} {recognized:?} {body}"
        );
    }
}

#[test]
fn url_is_derived_from_service_tailnet_and_port_not_a_host_name() {
    let first = policy::url("svc:ac", 10000, "example.com").unwrap();
    assert_eq!(first, "https://ac.example.com:10000/mcp");
    assert_eq!(first, policy::url("svc:ac", 10000, "example.com").unwrap());
    assert!(policy::url("device", 10000, "example.com").is_err());
    assert!(policy::url("svc:ac", 0, "example.com").is_err());
    assert!(policy::url("svc:ac", 10000, "host/host").is_err());
}

#[test]
fn approval_preview_is_bound_to_the_policy_plan_and_displayed_lines() {
    let base = json!({"acls": [], "hosts": {"existing": "100.64.0.8"}});
    let planned = policy::plan(&base, &effect()).unwrap();
    let bound = policy::bind_preview(&base, effect(), &planned).unwrap();
    let preview = bound.preview.as_ref().unwrap();
    let shown = policy::grounds(&preview.diff);
    assert!(policy::approval_matches_recorded_choice(
        &Effect::Acl(bound.clone()),
        Some(&preview.digest)
    ));
    assert!(!policy::approval_matches_recorded_choice(
        &Effect::Acl(bound.clone()),
        None
    ));
    assert!(policy::validate_for_apply(&bound, &base, &planned, &preview.summary, &shown,).is_ok());
    assert!(
        policy::validate_for_apply(
            &bound,
            &base,
            &planned,
            &preview.summary,
            &format!("{shown}+different visible rule\n"),
        )
        .is_err()
    );

    let mut changed_base = base;
    changed_base["hosts"]["concurrent"] = json!("100.64.0.9");
    let changed_plan = policy::plan(&changed_base, &bound).unwrap();
    assert!(
        policy::validate_for_apply(
            &bound,
            &changed_base,
            &changed_plan,
            &preview.summary,
            &shown,
        )
        .is_err()
    );
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "ac-tailscale-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn load_acl_from_reports_missing_credentials_for_empty_home() {
    let dir = TempDir::new("missing-creds");
    let loaded = api::load_acl_from(&dir.0).unwrap();
    assert!(matches!(loaded, Err(api::LoadError::MissingCredentials)));
}

#[test]
fn missing_credentials_maps_to_vault_missing_for_setup_and_failed_for_acl_and_reconcile() {
    let acl_messages = tick::test_acl_messages("tag:grokbot", "svc:ac", 10000);
    let setup_messages = tick::test_setup_messages("tag:grokbot", "svc:ac", 10000);
    let reconcile_messages = tick::test_reconcile_messages("tag:grokbot", "svc:ac", 10000);

    match tick::map_load_error(1, api::LoadError::MissingCredentials, &setup_messages) {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            assert_eq!(status, PlanStatus::VaultMissing);
            assert_eq!(attempts, 1);
            let comment = comment.unwrap();
            assert!(comment.contains(VAULT_RECIPE));
        }
        _ => panic!("expected Action::Set with VaultMissing"),
    }

    match tick::map_load_error(0, api::LoadError::MissingCredentials, &acl_messages) {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            assert_eq!(status, PlanStatus::Failed);
            assert_eq!(attempts, 0);
            let comment = comment.unwrap();
            assert!(comment.contains(&repair_hint()));
        }
        _ => panic!("expected Action::Set with Failed"),
    }

    match tick::map_load_error(2, api::LoadError::MissingCredentials, &reconcile_messages) {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            assert_eq!(status, PlanStatus::Failed);
            assert_eq!(attempts, 2);
            let comment = comment.unwrap();
            assert!(comment.contains("이전 승인 결과를 확인하지 못했습니다"));
            assert!(comment.contains(&repair_hint()));
        }
        _ => panic!("expected Action::Set with Failed"),
    }
}

#[test]
fn refused_and_uncertain_errors_preserve_hint_and_retry_behavior() {
    let acl_messages = tick::test_acl_messages("tag:grokbot", "svc:ac", 10000);
    let reconcile_messages = tick::test_reconcile_messages("tag:grokbot", "svc:ac", 10000);

    match tick::map_failure(0, api::Failure::Refused("HTTP 403".into()), &acl_messages) {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            assert_eq!(status, PlanStatus::Failed);
            assert_eq!(attempts, 0);
            assert_eq!(
                comment.unwrap(),
                format!("HTTP 403; 정책을 바꾸지 않았습니다.\n\n{}", repair_hint())
            );
        }
        _ => panic!("expected Action::Set for acl Refused"),
    }

    match tick::map_load_error(
        1,
        api::LoadError::Refused("HTTP 401".into()),
        &reconcile_messages,
    ) {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            assert_eq!(status, PlanStatus::Failed);
            assert_eq!(attempts, 1);
            let comment = comment.unwrap();
            assert_eq!(
                comment,
                "HTTP 401; 이전 승인 결과를 확인할 수 없어 정책을 바꾸지 않았습니다."
            );
            assert!(!comment.contains(&repair_hint()));
        }
        _ => panic!("expected Action::Set for reconcile Refused"),
    }

    match tick::map_load_error(
        0,
        api::LoadError::Uncertain("HTTP 503".into()),
        &acl_messages,
    ) {
        Action::Retry { attempts } => assert_eq!(attempts, 1),
        _ => panic!("expected Action::Retry for Uncertain below limit"),
    }
}

#[test]
fn retry_or_fail_retries_below_limit_and_fails_at_max_attempts() {
    for attempts in 0..(MAX_ATTEMPTS - 1) {
        match tick::test_retry_or_fail(attempts, "timeout".into()) {
            Action::Retry { attempts: next } => assert_eq!(next, attempts + 1),
            _ => panic!("expected Action::Retry for attempt {attempts}"),
        }
    }

    match tick::test_retry_or_fail(MAX_ATTEMPTS - 1, "timeout".into()) {
        Action::Set {
            status,
            attempts,
            comment,
        } => {
            assert_eq!(status, PlanStatus::Failed);
            assert_eq!(attempts, MAX_ATTEMPTS);
            assert!(comment.unwrap().contains("timeout"));
        }
        _ => panic!("expected Action::Set at MAX_ATTEMPTS"),
    }
}

#[test]
fn plan_acl_maps_malformed_and_unchanged_policies() {
    let acl_messages = tick::test_acl_messages("tag:grokbot", "svc:ac", 10000);
    let malformed = api::Acl {
        policy: json!({"grants": "not-an-array"}),
        etag: "\"v1\"".into(),
    };
    match tick::plan_acl(0, &malformed, &effect(), &acl_messages) {
        Err(Action::Set {
            status,
            attempts,
            comment,
        }) => {
            assert_eq!(status, PlanStatus::Failed);
            assert_eq!(attempts, 0);
            assert!(
                comment
                    .unwrap()
                    .starts_with("Tailscale 정책을 해석하지 못해 변경하지 않았습니다: ")
            );
        }
        _ => panic!("expected Failed action for malformed policy"),
    }

    let already = api::Acl {
        policy: json!({"grants": [{"src": ["tag:grokbot"], "dst": ["svc:ac"], "ip": ["tcp:10000"]}]}),
        etag: "\"v2\"".into(),
    };
    match tick::plan_acl(1, &already, &effect(), &acl_messages) {
        Err(Action::Set {
            status,
            attempts,
            comment,
        }) => {
            assert_eq!(status, PlanStatus::Applied);
            assert_eq!(attempts, 1);
            assert_eq!(
                comment.unwrap(),
                "Tailscale 접근 규칙 `tag:grokbot` → `svc:ac` `tcp:10000`은 이미 적용되어 있습니다."
            );
        }
        _ => panic!("expected Applied action for unchanged policy"),
    }
}
