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
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

pub(in crate::worker) const LOCAL: &str = "worker-local.json";

pub(in crate::worker) const PEERS: &str = "worker-peers.json";

pub(in crate::worker) const LOCAL_OVERLORD: &str = "worker-local-overlord.json";

pub(in crate::worker) const PEER_OVERLORD: &str = "worker-peers-overlord.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerReading {
    #[serde(default)]
    pub installed: Option<String>,
    #[serde(default)]
    pub running: Option<String>,
    pub checked_at: u64,
}

#[derive(Serialize, Deserialize)]
struct LocalServer {
    host: String,
    #[serde(flatten)]
    reading: ServerReading,
}

#[derive(Clone, Debug)]
pub struct TerminalReading {
    pub host: String,
    pub fresh: bool,
    pub installed: Option<String>,
    pub running: Option<String>,
    pub checked_at: u64,
}

fn valid_identity(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn local_store() -> Option<PathBuf> {
    if let Some(store) = env::var_os("AC_STORE").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(store));
    }
    let home = env::var_os("HOME")?;
    Some(Path::new(&home).join(".local/share/agent-company"))
}

pub fn binary_overlord_source() -> Option<&'static str> {
    let value = env!("AC_OVERLORD_SOURCE_HASH");
    (!value.is_empty()).then_some(value)
}

pub(in crate::worker) fn installed_source(root: &Path) -> Option<String> {
    if matches!(root.join("runtime").try_exists(), Ok(false)) {
        return binary_overlord_source().map(str::to_owned);
    }
    let text = fs::read_to_string(root.join("runtime/current/overlord-source")).ok()?;
    let value = text.trim();
    valid_identity(value).then(|| value.to_owned())
}

fn running_source(base: &str) -> Option<String> {
    overlord::terminal_source(base).filter(|value| valid_identity(value))
}

pub(in crate::worker) fn status(root: &Path, base: Option<&str>) -> ServerReading {
    ServerReading {
        installed: installed_source(root),
        running: base.and_then(running_source),
        checked_at: now_ms(),
    }
}

pub fn server_source(base: Option<&str>) -> ServerReading {
    ServerReading {
        installed: local_store().and_then(|store| installed_source(&store)),
        running: base.and_then(running_source),
        checked_at: now_ms(),
    }
}

pub(in crate::worker) fn known_host(root: &Path) -> Option<String> {
    load::<(Survey, Vec<String>)>(root, LOCAL)
        .map(|(survey, _)| survey.host)
        .or_else(|| load::<LocalServer>(root, LOCAL_OVERLORD).map(|entry| entry.host))
}

pub(in crate::worker) fn write_local_server(
    root: &Path,
    host: &str,
    reading: &ServerReading,
) -> Option<()> {
    let record = LocalServer {
        host: host.to_owned(),
        reading: reading.clone(),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(root).ok()?;
    serde_json::to_writer(&mut tmp, &record).ok()?;
    tmp.persist(root.join(LOCAL_OVERLORD)).ok()?;
    Some(())
}

fn peer_readings(root: &Path) -> BTreeMap<String, ServerReading> {
    let rows: BTreeMap<String, serde_json::Value> = load(root, PEER_OVERLORD).unwrap_or_default();
    rows.into_iter()
        .map(|(name, row)| (name, serde_json::from_value(row).unwrap_or_default()))
        .collect()
}

pub fn peer_source(root: &Path, name: &str, input: &str) -> Result<ServerReading> {
    let now = now_ms();
    let sample = serde_json::from_str::<ServerReading>(input)
        .ok()
        .filter(|row| row.checked_at <= now || rules::reading_fresh(row.checked_at, now, None))
        .map(|mut reading| {
            reading.installed = reading.installed.filter(|value| valid_identity(value));
            reading.running = reading.running.filter(|value| valid_identity(value));
            reading
        });
    if name.is_empty()
        || load::<(Survey, Vec<String>)>(root, LOCAL).is_some_and(|(here, peers)| {
            here.host == name || !peers.iter().any(|peer| peer == name)
        })
    {
        return Err("Peer absent from the controller roster".into());
    }
    let mut peers = peer_readings(root);
    if let Some(known) = peers.get(name)
        && let Some(reading) = &sample
        && known.checked_at >= reading.checked_at
        && (known.checked_at <= now || rules::reading_fresh(known.checked_at, now, None))
    {
        return Ok(known.clone());
    }
    let reading = sample.unwrap_or(ServerReading {
        checked_at: now,
        ..ServerReading::default()
    });
    peers.insert(name.to_owned(), reading.clone());
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(&mut tmp, &peers)?;
    tmp.persist(root.join(PEER_OVERLORD))?;
    Ok(reading)
}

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

fn terminal(host: String, now: u64, reading: ServerReading) -> TerminalReading {
    TerminalReading {
        host,
        fresh: rules::reading_fresh(reading.checked_at, now, None),
        installed: reading.installed.filter(|value| valid_identity(value)),
        running: reading.running.filter(|value| valid_identity(value)),
        checked_at: reading.checked_at,
    }
}

pub fn terminal_readings(root: &Path, now: u64) -> Vec<TerminalReading> {
    let local = load::<LocalServer>(root, LOCAL_OVERLORD);
    let mut peers = peer_readings(root);
    let (host, mut names): (_, BTreeSet<String>) = match load::<(Survey, Vec<String>)>(root, LOCAL)
    {
        Some((survey, roster)) => (Some(survey.host), roster.into_iter().collect()),
        None => {
            let imported: BTreeMap<String, serde_json::Value> =
                load(root, PEERS).unwrap_or_default();
            (
                local.as_ref().map(|entry| entry.host.clone()),
                imported.into_keys().chain(peers.keys().cloned()).collect(),
            )
        }
    };
    let mut rows = Vec::new();
    if let Some(host) = host {
        names.remove(&host);
        let mut reading = local
            .filter(|entry| entry.host == host)
            .map(|entry| entry.reading)
            .unwrap_or_default();
        if reading.installed != installed_source(root) {
            reading.installed = None;
        }
        rows.push(terminal(host, now, reading));
    }
    for name in names.into_iter().filter(|name| !name.is_empty()) {
        let reading = peers.remove(&name).unwrap_or_default();
        rows.push(terminal(name, now, reading));
    }
    rows
}

pub fn credits(store: Option<&Path>, cli: &str) -> Option<credit::Reading> {
    if !uses_credits(cli) {
        return None;
    }
    let (local, _) = readings(store?);
    local?.agents.get(cli)?.credits.clone()
}
