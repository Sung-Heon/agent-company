use super::{credit, facts, lane::Lane};
use crate::worker::members;
use crate::{
    storage,
    worker::{
        Result, accounts,
        admission::uses_credits,
        overlord, rotation_generated as rules,
        this_machine::{self, now_ms},
    },
};
use ac_agents::{account::RouteProblem, worker::WORKERS};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

pub(in crate::worker) const LOCAL: &str = "worker-local.json";

pub(in crate::worker) const PEERS: &str = "worker-peers.json";

/// Whether AGENT starts only on a configured route: OpenCode runs the installation's free-first
/// pair, and a peer without one would run its built-in Go default.
pub(in crate::worker) fn routed(agent: &str) -> bool {
    agent == "opencode"
}

impl Survey {
    /// The CLIs this survey cannot start on their route. A reservation adds them to the peer's
    /// skip list, because the peer chooses its CLI itself and an older one ignores the route.
    pub(super) fn unrouted(&self) -> Vec<String> {
        WORKERS
            .iter()
            .filter(|w| {
                let free = self.agents.get(w.name).is_some_and(|r| r.free);
                !rules::route_ready(routed(w.name), free)
            })
            .map(|w| w.name.to_owned())
            .collect()
    }
}

impl Survey {
    pub(in crate::worker) fn overloaded(&self, at: u64) -> bool {
        self.machine
            .as_ref()
            .is_some_and(|facts| facts.overloaded(at))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::worker) struct Survey {
    pub host: String,
    pub checked_at: u64,
    pub agents: BTreeMap<String, Reading>,
    /// What the host read about itself, with its own time; absent from older peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<facts::Facts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<members::Member>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::worker) struct Reading {
    pub profile: Profile,
    pub observer: Option<bool>,
    pub configured: Option<bool>,
    pub quota: Option<accounts::Quota>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_quota: Option<accounts::Quota>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_cli_at: Option<u64>,
    /// A configured OpenCode free route, which starts without a positive Go balance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) route: Option<Lane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<credit::Reading>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(in crate::worker) enum Profile {
    Recognized,
    LoginRequired,
    Missing,
    Unverified,
    GoLogin,
    Unresolved,
    Auth,
    Own,
    Keyless,
    Unchosen,
}

pub(in crate::worker) fn survey_with(base: &str) -> Result<(Survey, Vec<String>)> {
    let roster = overlord::roster(base)?;
    let caps = overlord::capabilities(base).ok();
    let quotas = overlord::quotas(base).unwrap_or_default();
    let accounts = accounts::accounts(&quotas);
    let config = this_machine::agents_path()
        .and_then(|path| accounts::configured(&path))
        .ok();
    let checked_at = now_ms();
    let mut agents = BTreeMap::new();
    for spec in WORKERS {
        let binding = accounts::discovered_binding(spec.name);
        let observer = caps.as_ref().map(|caps| accounts::observable(caps, spec));
        let verified = binding
            .as_ref()
            .ok()
            .and_then(|b| b.verified_provider_key(accounts::PROVIDER_KEYS).ok());
        let profile = match &binding {
            Ok(_) if verified.is_some() => Profile::Recognized,
            Err(e) if e.is::<ac_agents::account::LoginRequired>() => Profile::LoginRequired,
            Err(e) if e.to_string() == "Worker CLI is not installed" => Profile::Missing,
            Err(e) if e.is::<ac_agents::account::GoLogin>() => Profile::GoLogin,
            Err(e) => match e.downcast_ref::<RouteProblem>() {
                Some(RouteProblem::Profile) => Profile::Unresolved,
                Some(RouteProblem::Auth) => Profile::Auth,
                Some(RouteProblem::Own) => Profile::Own,
                Some(RouteProblem::Key) => Profile::Keyless,
                Some(RouteProblem::Unchosen) => Profile::Unchosen,
                Some(RouteProblem::Opengateway) => Profile::Auth,
                None => Profile::Unverified,
            },
            _ => Profile::Unverified,
        };
        let account = binding
            .as_ref()
            .ok()
            .filter(|_| profile == Profile::Recognized)
            .map(|b| b.account());
        let free = spec.name == "opencode";
        let listed = matches!((&config, account), (Some(Some(entries)), Some(account))
            if accounts::names_account(entries, spec.name, account));
        let configured = config.as_ref().map(|entries| entries.is_none() || listed);
        let route = binding
            .as_ref()
            .ok()
            .filter(|_| profile == Profile::Recognized)
            .and_then(|b| Lane::read(b, listed));
        let credits = (spec.name == "pi" && profile == Profile::Recognized)
            .then(|| credit::collect(verified.flatten().as_ref()));
        // A profile alone can explain a failed probe, never authorize a start.
        let missing = format!("{} CLI not found by the service", spec.name);
        let profile_only = if account.is_none() && accounts.iter().any(|a| a["error"] == missing) {
            ac_agents::account::profile_account(spec.name, accounts::PROVIDER_KEYS).ok()
        } else {
            None
        };
        let local = account
            .or(profile_only.as_deref())
            .and_then(|id| accounts::matching_account(accounts, id, spec.provider).ok());
        let [quota, other_quota] = local
            .filter(|_| profile == Profile::Recognized)
            .map_or([None, None], |a| accounts::model_quotas(a, checked_at));
        // A failed refresh can retain older windows and their timestamp.
        let missing_cli_at = local
            .filter(|a| a["error"] == missing)
            .and_then(|_| quotas["updated_at"].as_u64());
        agents.insert(
            spec.name.to_owned(),
            Reading {
                profile,
                observer,
                configured,
                quota,
                other_quota,
                missing_cli_at,
                free,
                route,
                credits,
            },
        );
    }
    Ok((
        Survey {
            machine: Some(facts::observe(&roster.local, now_ms())),
            host: roster.local,
            checked_at,
            agents,
            members: Vec::new(),
        },
        roster.peers.into_keys().collect(),
    ))
}

pub(in crate::worker) fn load<T: serde::de::DeserializeOwned>(
    root: &Path,
    file: &str,
) -> Option<T> {
    let input = storage::open_regular(&root.join(file), false).ok()?;
    if input.metadata().ok()?.len() > 1024 * 1024 {
        return None;
    }
    serde_json::from_reader(std::io::BufReader::new(input)).ok()
}

pub(in crate::worker) fn readings(
    root: &Path,
) -> (Option<Survey>, BTreeMap<String, Option<Survey>>) {
    let local = load::<(Survey, Vec<String>)>(root, LOCAL);
    let mut remote = BTreeMap::new();
    if let Some((here, peers)) = &local {
        for name in peers {
            if !name.is_empty() && name != &here.host {
                remote.insert(name.clone(), None);
            }
        }
    }
    let here = local
        .as_ref()
        .map_or("This machine", |(s, _)| s.host.as_str());
    let imported: BTreeMap<String, serde_json::Value> = load(root, PEERS).unwrap_or_default();
    for (name, raw) in imported {
        if name.is_empty() || name == here {
            continue;
        }
        let survey = serde_json::from_value::<Survey>(raw)
            .ok()
            .filter(|s| s.host == name);
        remote.insert(name, survey);
    }
    (local.map(|v| v.0), remote)
}

pub fn credits(store: Option<&Path>, cli: &str) -> Option<credit::Reading> {
    if !uses_credits(cli) {
        return None;
    }
    let (local, _) = readings(store?);
    local?.agents.get(cli)?.credits.clone()
}
