use super::Result;
use super::{
    accounts::{
        self, Entry, PROVIDER_KEYS, configured, discovered_binding, names_account, observable,
    },
    opencode, overlord, rotation_generated, seat_settings, this_machine,
};
use ac_agents::{
    account::Binding,
    worker::{WORKERS, worker},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    time::Duration,
};

pub(super) fn inventory() -> Value {
    let caps = this_machine::base()
        .ok()
        .and_then(|base| overlord::capabilities(&base).ok());
    Value::Array(
        WORKERS
            .iter()
            .map(|worker| {
                let profile = discovered_binding(worker.name);
                let delivery = caps.as_ref().and_then(|c| overlord::delivers(c, worker.name));
                let supported = worker.delivery_supported(
                    profile.as_ref().ok().map(|binding| binding.opencode_db()),
                    Some("from Settings"),
                );
                let delivery = delivery.map(|advertised| advertised && supported);
                serde_json::json!({
                    "agent": worker.name,
                    "account": profile.as_ref().ok().map(|b| b.account()),
                    "route": profile.as_ref().ok().and_then(|b| b.route()),
                    "working_shortcuts": ac_agents::worker::bindings::shortcuts(worker.name),
                    "delivery": delivery,
                    "recognized": profile.is_ok() || profile.as_ref().is_err_and(|e| e.is::<ac_agents::account::GoLogin>()),
                    "problem": profile.err().map(|e| e.to_string()),
                    "observer": caps.as_ref().map(|c| observable(c, worker)),
                })
            })
            .collect(),
    )
}

/// One automatic choice: the CLI, its bound login and what it may run.
pub(super) struct Selected {
    pub agent: String,
    pub admitted: super::admission::Admitted,
    pub binding: Binding,
    pair: Option<opencode::Pair>,
    fallback: bool,
}

impl Selected {
    /// Writes what `launch::begin` reads back in the pane.
    pub(super) fn record(&self, record: &mut Value) {
        if let Some(pair) = &self.pair {
            record["go_model"] = json!(pair.go);
            record["go_fallback"] = json!(self.fallback);
        }
    }
}

pub(super) fn select(store: &Path, base: &str) -> Result<Selected> {
    let db = crate::storage::read_database(&store.join("journal.sqlite3"))?;
    let models = seat_settings::settings(&db)?.models;
    let credits = |agent: &str| super::admission::read_credits(Some(store), agent);
    select_with(
        store,
        base,
        &models,
        &|| super::admission::selection(seat_settings::settings(&db)),
        &credits,
    )
}

/// Selects with the skip list the caller reads: the local switch, or the controller's for a peer.
pub(super) fn select_with(
    store: &Path,
    base: &str,
    models: &BTreeMap<String, Vec<String>>,
    skips: &dyn Fn() -> Result<Vec<String>>,
    credits: &dyn Fn(&str) -> Option<super::machines::credit::Reading>,
) -> Result<Selected> {
    let path = this_machine::agents_path()?;
    let skip = skips()?;
    let config = configured(&path)?;
    let caps = overlord::capabilities(base)?;
    let mut bindings = HashMap::new();
    let mut opencode_reason: Option<String> = None;
    let snapshot = overlord::quotas(base).unwrap_or_default();
    for spec in WORKERS {
        let skipped = skip.iter().any(|s| s == spec.name);
        if !observable(&caps, spec) || skipped {
            if spec.name == "opencode" {
                opencode_reason = Some(if skipped {
                    "OpenCode is skipped on this host".to_owned()
                } else {
                    "OpenCode is not observable on this Overlord".to_owned()
                });
            }
            continue;
        }
        let binding = match discovered_binding(spec.name) {
            Ok(binding) => binding,
            Err(error) => {
                if spec.name == "opencode" {
                    opencode_reason = Some(format!("OpenCode binding is unavailable: {error}"));
                }
                continue;
            }
        };
        if config
            .as_ref()
            .is_some_and(|entries| !names_account(entries, spec.name, binding.account()))
        {
            if spec.name == "opencode" {
                opencode_reason = Some(
                    "OpenCode is disabled or its login does not match the configured account"
                        .to_owned(),
                );
            }
            continue;
        }
        let listed = models.get(spec.name).map_or(&[][..], Vec::as_slice);
        match opencode::pair(spec.name, listed) {
            Ok(pair) => {
                bindings.insert(spec.name, (binding, pair));
                if spec.name == "opencode" {
                    opencode_reason = None;
                }
            }
            Err(error) => {
                if spec.name == "opencode" {
                    opencode_reason = Some(format!("OpenCode is unavailable: {error}"));
                }
            }
        }
    }
    let deliverable = |agent: &str| match bindings.get(agent) {
        Some((binding, _)) => {
            let advertised = overlord::delivers(&caps, agent);
            advertised != Some(false)
                && (advertised.is_none()
                    || worker(agent).is_some_and(|spec| {
                        spec.delivery_supported(Some(binding.opencode_db()), None)
                    }))
        }
        None => false,
    };
    // A free route's models are checked after the cursor commits and outside its lock. A failed check
    // excludes it and chooses again from that cursor, which is the next CLI in ring order.
    let mut failed: Option<(String, String)> = None;
    let (choice, positive, admitted) = loop {
        let excluded = failed.as_ref().map(|(agent, _)| agent.as_str());
        let choose = |prefer: bool, excluded: Option<&str>| {
            let mut available = |entry: &Entry| {
                excluded != Some(entry.agent.as_str())
                    && (!prefer || deliverable(&entry.agent))
                    && bindings.get(entry.agent.as_str()).is_some_and(|(b, _)| {
                        b.account() == entry.account && b.verify(PROVIDER_KEYS).is_ok()
                    })
            };
            let blocked = || {
                opencode_reason.clone().or_else(|| {
                    let error = bindings.get("opencode")?.0.verify(PROVIDER_KEYS).err()?;
                    Some(format!("OpenCode login verification failed: {error}"))
                })
            };
            let binding = |agent: &str| bindings.get(agent).map(|(b, _)| b);
            choose_with(
                store,
                &path,
                &snapshot,
                skips,
                Probe {
                    available: &mut available,
                    binding: &binding,
                    free_blocked: &blocked,
                    credits,
                    models,
                },
            )
        };
        let (choice, positive, admitted) = choose(true, excluded)
            .or_else(|_| choose(false, excluded))
            .map_err(|e| match &failed {
                Some((agent, reason)) => format!("{e}; {agent} model check: {reason}"),
                None => e.to_string(),
            })?;
        let checked = match bindings.get(choice.as_str()) {
            Some((binding, Some(pair))) if failed.is_none() => {
                let fallback = rotation_generated::go_fallback(true, positive);
                opencode::check(binding, pair, fallback)
            }
            _ => Ok(()),
        };
        match checked {
            Ok(()) => break (choice, positive, admitted),
            Err(reason) => failed = Some((choice, reason)),
        }
    };
    let (binding, pair) = bindings
        .remove(choice.as_str())
        .ok_or("The selected account could not be bound")?;
    let fallback = rotation_generated::go_fallback(pair.is_some(), positive);
    Ok(Selected {
        agent: choice,
        admitted,
        binding,
        pair,
        fallback,
    })
}

struct Probe<'a> {
    available: &'a mut dyn FnMut(&Entry) -> bool,
    binding: &'a dyn Fn(&str) -> Option<&'a Binding>,
    free_blocked: &'a dyn Fn() -> Option<String>,
    credits: &'a dyn Fn(&str) -> Option<super::machines::credit::Reading>,
    models: &'a BTreeMap<String, Vec<String>>,
}

fn choose_with(
    store: &Path,
    path: &Path,
    quotas: &Value,
    skip: impl FnOnce() -> Result<Vec<String>>,
    probe: Probe<'_>,
) -> Result<(String, bool, super::admission::Admitted)> {
    let mut db = Connection::open(store.join("worker-rotation.sqlite"))?;
    db.busy_timeout(Duration::from_secs(5))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let skip = skip()?;
    let entries = configured(path)?.unwrap_or_else(|| {
        WORKERS
            .iter()
            .map(|spec| Entry {
                agent: spec.name.into(),
                account: (probe.binding)(spec.name)
                    .map_or_else(String::new, |b| b.account().to_owned()),
                _enabled: None,
            })
            .collect()
    });
    let now = this_machine::now_ms();
    let accounts = accounts::accounts(quotas);
    let (mut unknown, mut exhausted) = (0, 0);
    tx.execute_batch("CREATE TABLE IF NOT EXISTS cursor (id INTEGER PRIMARY KEY CHECK(id = 1), agent TEXT NOT NULL, account TEXT NOT NULL);")?;
    let last: Option<String> = tx
        .query_row("SELECT agent FROM cursor WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    let mut positive = HashSet::new();
    let mut admitted_map = HashMap::new();
    let candidates: Vec<_> = entries
        .iter()
        .map(|entry| {
            use rotation_generated::{Allowance, CliVerdict, Switch};
            let switch = super::admission::peer_switch(&skip, &entry.agent);
            let models = probe
                .models
                .get(&entry.agent)
                .map_or(&[][..], Vec::as_slice);
            let gate = super::admission::decide(
                &entry.agent,
                (probe.binding)(&entry.agent),
                Some(path),
                accounts,
                (probe.credits)(&entry.agent).as_ref(),
                now,
                models,
            );
            let (allowances, reading) = match gate {
                Ok(reading) => reading,
                Err(refusal) => {
                    if switch == Switch::On {
                        match refusal.verdict {
                            CliVerdict::QuotaUnreadable => unknown += 1,
                            _ => exhausted += 1,
                        }
                    }
                    return rotation_generated::Candidate {
                        id: entry.agent.clone(),
                        enabled: switch == Switch::On,
                        available: false,
                    };
                }
            };
            if reading == Allowance::Left {
                positive.insert(entry.agent.clone());
            }
            let admitted = super::admission::admit(&entry.agent, switch, models, &allowances);
            if let Err(refusal) = &admitted {
                match refusal.verdict {
                    CliVerdict::QuotaUnreadable => unknown += 1,
                    CliVerdict::Exhausted => exhausted += 1,
                    _ => (),
                }
            }
            let can_run = admitted.is_ok() && (probe.available)(entry);
            if can_run && let Ok(token) = admitted {
                admitted_map.insert(entry.agent.clone(), token);
            }
            rotation_generated::Candidate {
                id: entry.agent.clone(),
                enabled: switch == Switch::On,
                available: can_run,
            }
        })
        .collect();
    let note = (probe.free_blocked)()
        .map(|note| format!("; {note}"))
        .unwrap_or_default();
    let choice = super::rotation_generated::choose(&last, &candidates)
        .ok_or_else(|| format!("No enabled worker CLI has both a usable quota and a matching login: {exhausted} exhausted, {unknown} unknown{note}"))?;
    let admitted = admitted_map
        .remove(&choice)
        .ok_or("Selected agent has no admission token")?;
    let entry = entries
        .iter()
        .find(|entry| entry.agent == choice)
        .ok_or("Selected agent disappeared")?;
    tx.execute("INSERT INTO cursor (id, agent, account) VALUES (1, ?1, ?2) ON CONFLICT(id) DO UPDATE SET agent = excluded.agent, account = excluded.account", params![entry.agent, entry.account])?;
    tx.commit()?;
    Ok((
        entry.agent.clone(),
        positive.contains(&entry.agent),
        admitted,
    ))
}

#[cfg(test)]
#[path = "rotation_tests.rs"]
mod tests;
