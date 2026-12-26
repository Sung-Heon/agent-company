use super::{Result, overlord, pi_setup, rotation_generated};
use ac_agents::account::{Binding, GO_METERS};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashSet, fs, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub agent: String,
    pub account: String,
    #[serde(rename = "enabled", default)]
    pub _enabled: Option<bool>,
}

pub(super) fn discovering(path: &Path) -> Result<bool> {
    if std::env::var_os("AC_WORKER_AGENTS").is_some_and(|v| !v.is_empty()) {
        return Ok(false);
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
        Ok(_) => Ok(false),
    }
}

pub(super) fn configured(path: &Path) -> Result<Option<Vec<Entry>>> {
    if discovering(path)? {
        return Ok(None);
    }
    let bytes = fs::read(path)
        .map_err(|e| format!("Cannot read worker configuration {}: {e}", path.display()))?;
    if bytes.len() > 65536 {
        return Err("Worker configuration exceeds 64 KiB".into());
    }
    let entries: Vec<Entry> = serde_json::from_slice(&bytes)?;
    if entries.len() > 128 {
        return Err("Worker configuration exceeds 128 entries".into());
    }
    let mut identities = HashSet::new();
    for entry in &entries {
        if entry.agent.trim().is_empty()
            || entry.account.trim().is_empty()
            || !identities.insert(&entry.agent)
        {
            return Err(
                "Worker entries must have nonempty agent and account, and distinct agent names"
                    .into(),
            );
        }
    }
    Ok(Some(entries))
}

pub(super) fn names_account(entries: &[Entry], agent: &str, account: &str) -> bool {
    entries
        .iter()
        .any(|e| e.agent == agent && e.account == account)
}

pub(super) const PROVIDER_KEYS: ac_agents::account::ProviderKeys =
    &crate::vault::worker_provider_key;

pub(super) fn discovered_binding(agent: &str) -> Result<Binding> {
    let binding = Binding::discover(agent, PROVIDER_KEYS)?;
    if agent == "pi" {
        pi_setup::verify(&binding.pi_root()?, &binding.executable("pi")?)?;
    }
    Ok(binding)
}

pub(super) fn observable(caps: &Value, spec: &ac_agents::worker::Worker) -> bool {
    overlord::observes(caps, spec)
        && (spec.provider != "muse" || overlord::builtin(caps, "muse-quota", "quota"))
}

pub(super) fn usage_unreadable(binding: &Binding) -> bool {
    binding.route().is_some_and(|route| !route.readable)
}

#[derive(serde::Serialize, Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Quota {
    pub positive: bool,
    pub updated_at: u64,
    pub reset_at: Option<u64>,
}

impl Quota {
    pub(super) fn fresh(&self, now: u64) -> bool {
        rotation_generated::reading_fresh(self.updated_at, now, self.reset_at)
    }
}

/// An unavailable feed provides no evidence of credit, even for a single CLI.
pub(super) fn accounts(snapshot: &Value) -> &[Value] {
    snapshot["accounts"].as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn matching_account<'a>(
    accounts: &'a [Value],
    id: &str,
    provider: &str,
) -> std::result::Result<&'a Value, &'static str> {
    let mut matching = accounts
        .iter()
        .filter(|account| account["id"].as_str() == Some(id));
    let account = matching.next().ok_or("is not in the quota feed")?;
    if matching.next().is_some() {
        return Err("is ambiguous in the quota feed");
    }
    if account["provider"].as_str() != Some(provider) {
        return Err("provider does not match");
    }
    Ok(account)
}

pub(super) fn observed(account: &Value, now: u64) -> std::result::Result<Quota, &'static str> {
    if !account["error"].is_null() {
        return Err("quota read failed");
    }
    let quota = complete(account).ok_or("reading is incomplete")?;
    if quota.fresh(now) {
        Ok(quota)
    } else if quota.reset_at.is_some_and(|at| at <= now) {
        Err("quota reset has passed")
    } else {
        Err("reading is stale")
    }
}

fn complete(account: &Value) -> Option<Quota> {
    let windows = account["windows"].as_array().filter(|w| !w.is_empty())?;
    let provider = account["provider"].as_str();
    let required: &[&str] = match provider {
        Some("google") if account["gemini"] == true => &["7d", "5h"],
        Some("muse") if windows.len() == 2 => &["window", "weekly"],
        Some("go") if windows.len() == GO_METERS.len() => &GO_METERS.map(|(_, label)| label),
        Some("google" | "muse" | "go") => return None,
        _ => &[],
    };
    for label in required {
        let mut same = windows.iter().filter(|w| w["label"] == *label);
        let first = same.next()?;
        let dated =
            first["resets_at"].as_u64().is_some_and(|at| at > 0) || first["remaining"] == 0.0;
        if same.next().is_some() || (provider != Some("go") && !dated) {
            return None;
        }
    }
    let mut positive = true;
    let mut reset_at = None;
    for window in windows {
        if let Some(reset) = window.get("resets_at").filter(|r| !r.is_null()) {
            let seconds = reset.as_u64()?;
            if seconds != 0 {
                let at = seconds.checked_mul(1000)?;
                reset_at = Some(reset_at.map_or(at, |old: u64| old.min(at)));
            }
        }
        let remaining = window["remaining"]
            .as_f64()
            .filter(|n| (0.0..=100.0).contains(n))?;
        positive &= remaining > 0.0;
    }
    Some(Quota {
        positive,
        updated_at: account["updated_at"].as_u64()?,
        reset_at,
    })
}

pub(super) fn model_quotas(account: &Value, now: u64) -> [Option<Quota>; 2] {
    let other = account["other_windows"].as_array().map(|windows| {
        let mut account = account.clone();
        account["windows"] = windows.clone().into();
        observed(&account, now).unwrap_or_default()
    });
    [observed(account, now).ok(), other]
}
