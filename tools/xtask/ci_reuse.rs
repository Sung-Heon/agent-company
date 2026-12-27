use super::verify_job::{complete_list, recorded_pair, successful_job, verified_tree};
use crate::{generated::ci_reusable, process::Result};
use serde_json::{Value, json};
use std::{collections::BTreeMap, env, fs};

pub(super) const SUITES: [(&str, u64); 4] = [("formal", 1), ("rust", 5), ("web", 5), ("docs", 1)];

pub(super) fn parts() -> Value {
    let listed = SUITES.map(|(name, parts)| (name.to_owned(), json!(Vec::from_iter(1..=parts))));
    Value::Object(listed.into_iter().collect())
}

pub(super) fn suite_jobs() -> impl Iterator<Item = String> {
    SUITES.into_iter().flat_map(|(name, parts)| {
        (1..=parts).map(move |part| match parts {
            1 => name.into(),
            _ => format!("{name} ({part})"),
        })
    })
}

fn part_of(parts: u64, text: &str) -> Result<u64> {
    text.parse()
        .ok()
        .filter(|part| (1..=parts).contains(part))
        .ok_or_else(|| format!("Part {text:?} is not one of {parts}").into())
}

pub(in super::super) fn part(suite: &str) -> Result<(u64, u64)> {
    let found = SUITES.into_iter().find(|(name, _)| *name == suite);
    let (_, parts) = found.ok_or("Unknown suite")?;
    Ok((part_of(parts, &env::var("CI_PART")?)?, parts))
}

fn latest_verify<'a>(
    data: &'a Value,
    sha: &str,
    number: u64,
    current: Option<u64>,
) -> Result<(u64, &'a Value)> {
    let mut runs = BTreeMap::new();
    for run in complete_list(data, "workflow_runs")? {
        let id = run["id"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("Invalid run ID")?;
        if run["name"] != "Verify" || run["event"] != "pull_request" || run["head_sha"] != sha {
            return Err("Unexpected Verify run".into());
        }
        if Some(id) == current {
            continue;
        }
        if runs.insert(id, run).is_some() {
            return Err("Duplicate Verify run".into());
        }
    }
    // Merged runs can lose their PR links. Only skip a run known to belong
    // to other PRs. An unassigned success still needs both stamps.
    runs.into_iter()
        .rfind(|(_, run)| {
            run["pull_requests"].as_array().is_none_or(|links| {
                links.is_empty()
                    || links
                        .iter()
                        .any(|p| p["number"].as_u64().is_none_or(|n| n == 0 || n == number))
            })
        })
        .ok_or_else(|| "Missing Verify run".into())
}

pub(super) fn successful_steps<'a>(
    data: &'a Value,
    name: &str,
    id: u64,
    attempt: u64,
    head: &str,
) -> Result<&'a [Value]> {
    let job = successful_job(data, name, id, head, |a| a == attempt)?;
    Ok(job["steps"].as_array().ok_or("Missing steps")?)
}

pub(super) fn matching_run(
    sha: &str,
    base: &str,
    tree: &str,
    number: u64,
    current: Option<u64>,
    get: impl Fn(&str) -> Result<Value>,
) -> Result<Option<u64>> {
    let runs = get(&format!(
        "actions/workflows/verify.yml/runs?head_sha={sha}&event=pull_request&per_page=100"
    ))?;
    let (id, latest) = latest_verify(&runs, sha, number, current)?;
    let green = latest["status"] == "completed" && latest["conclusion"] == "success";
    if !green {
        return Ok(None);
    }
    let attempt = latest["run_attempt"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("Invalid Verify attempt")?;
    let jobs = get(&format!("actions/runs/{id}/jobs?per_page=100"))?;
    let steps = successful_steps(&jobs, "verify", id, attempt, sha)?;
    let same = verified_tree(steps, sha) == Some(tree)
        && recorded_pair(steps, number, sha).is_some_and(|(tested_base, _)| tested_base == base);
    if !ci_reusable(green, same) {
        return Ok(None);
    }
    if current.is_some() {
        for name in suite_jobs() {
            successful_job(&jobs, &name, id, sha, |a| a == attempt)?;
        }
    }
    Ok(Some(id))
}

pub(super) fn workflow_cases() -> Result {
    let workflow = fs::read_to_string(".github/workflows/verify.yml")?;
    let types = workflow
        .lines()
        .skip_while(|l| *l != "  pull_request:")
        .nth(1)
        .and_then(|l| l.trim().strip_prefix("types: ["))
        .and_then(|l| l.strip_suffix(']'))
        .ok_or("pull_request lacks types")?;
    for kind in ["opened", "synchronize", "reopened", "ready_for_review"] {
        assert!(
            types.split(',').any(|t| t.trim() == kind),
            "pull_request types lack {kind}"
        );
    }
    assert!(workflow.contains("CI_PR_NUMBER: ${{ github.event.pull_request.number }}"));
    for (name, parts) in SUITES.into_iter().filter(|(_, parts)| *parts > 1) {
        let (_, job) = workflow
            .split_once(&format!("\n  {name}:\n"))
            .ok_or("Missing suite job")?;
        let job = job.split("\n\n").next().unwrap_or_default();
        assert!(
            job.contains(&format!("fromJSON(needs.plan.outputs.parts).{name} }}}}"))
                && job.contains("CI_PART: ${{ matrix.part }}"),
            "verify.yml must start the {name} parts that the plan lists"
        );
        assert!((1..=parts).all(|part| part_of(parts, &part.to_string()).is_ok()));
        for bad in ["", "0", "all", &(parts + 1).to_string()] {
            assert!(part_of(parts, bad).is_err(), "{bad}");
        }
    }
    Ok(())
}
