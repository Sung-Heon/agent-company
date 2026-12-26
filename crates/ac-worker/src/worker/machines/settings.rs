use crate::worker::ledger;
use crate::worker::machines::survey::readings;
use crate::worker::rotation_generated as rules;
use crate::worker::this_machine::now_ms;
use ac_agents::worker::WORKERS;
use std::{collections::BTreeMap, path::Path};

/// Each machine's CLI settings by roster name, for the reach reading: when its survey was taken,
/// whether that is still current, and per CLI what the machine's own configuration says and
/// whether the central switch skips it there. A value from an expired survey is withheld.
pub fn settings(
    root: &Path,
    seat: &super::super::seat_settings::Settings,
) -> BTreeMap<String, serde_json::Value> {
    let (local, remote) = readings(root);
    let time = now_ms();
    local
        .into_iter()
        .map(|s| (s.host.clone(), Some(s)))
        .chain(remote)
        .map(|(host, survey)| {
            let fresh = survey
                .as_ref()
                .is_some_and(|s| rules::reading_fresh(s.checked_at, time, None));
            let skips = seat.skipped_for(&host);
            let clis: Vec<_> = WORKERS
                .iter()
                .map(|spec| {
                    let read = survey
                        .as_ref()
                        .filter(|_| fresh)
                        .and_then(|s| s.agents.get(spec.name));
                    serde_json::json!({"name":spec.name,"profile":read.map(|r| r.profile),
                        "configured":read.and_then(|r| r.configured),
                        "skipped":skips.iter().any(|s| s == spec.name)})
                })
                .collect();
            // The latest request this machine's worker loop made to the controller, and the
            // latest read the controller refused one of its workers, each with its age; absent
            // when there was none, which a local machine never has.
            let kept = |kind| kept(root, &host, kind, time);
            let (request, refusal) = (kept("request"), kept("refusal"));
            let value = serde_json::json!({"checked_at":survey.as_ref().map(|s| s.checked_at),
                "fresh":fresh,"skip":seat.entries(),"clis":clis,"peer_request":request,"peer_refusal":refusal});
            (host, value)
        })
        .collect()
}

fn kept(root: &Path, host: &str, kind: &str, time: u64) -> Option<serde_json::Value> {
    let mut value = ledger::noted(root, host, kind)?;
    let age = time.saturating_sub(value["at"].as_u64()?) / 1000;
    value["age_seconds"] = age.into();
    Some(value)
}

pub(super) fn peer_state(root: &Path, host: &str, time: u64) -> Option<&'static str> {
    let refusal = kept(root, host, "refusal", time)
        .filter(|v| v["age_seconds"].as_u64().is_some_and(|s| s <= 120));
    let last = refusal.or_else(|| kept(root, host, "request", time))?;
    if last["ok"] == false {
        return Some(match last["problem"].as_str().unwrap_or("") {
            s if s.contains("403") => "peer refused · HTTP 403",
            s if s.contains("PATH") => "peer service PATH failure",
            _ => "peer request failed · check Reach",
        });
    }
    match last["reason"].as_str()? {
        "exhausted" => Some("restart limit reached"),
        "overloaded" if last["age_seconds"].as_u64().is_some_and(|s| s <= 120) => {
            Some("overloaded")
        }
        "ineligible" => Some("no eligible worker"),
        _ => None,
    }
}
