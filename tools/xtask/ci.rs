use super::generated::*;
use super::launch::suite;
use super::process::{Result, command, git, output, run};
use super::scope::{changed, independent, lean, oid, playwright_scope};
use serde_json::{Value, json};
use std::{env, fs, io::Write, path::Path, process::Stdio};

#[path = "../../crates/ac-landing/src/landing/verify_job.rs"]
mod verify_job;
use verify_job::unique_step;

#[path = "meta_command.rs"]
pub(super) mod meta_command;
#[path = "ci_reuse.rs"]
mod reuse;
pub(super) use reuse::part;
use reuse::{SUITES, matching_run, successful_steps};

pub(super) fn local_cases() -> Result {
    let exe = env::current_exe()?;
    run(suite(exe.to_str().ok_or("Invalid executable")?, false)?.arg("ci-test"))
}

fn api(path: &str) -> Result<Value> {
    let repo = env::var("GITHUB_REPOSITORY")?;
    Ok(serde_json::from_str(&output(
        command("gh").args(["api", &format!("repos/{repo}/{path}")]),
    )?)?)
}

fn proof(head: &str, base: &str, tree: &str, get: impl Fn(&str) -> Result<Value>) -> Result<bool> {
    if !oid(head) || !oid(base) || !oid(tree) {
        return Ok(false);
    }
    let pulls = get("pulls?state=closed&sort=updated&direction=desc&per_page=30")?;
    let pr = pulls
        .as_array()
        .ok_or("No pull requests")?
        .iter()
        .find(|p| {
            p["merge_commit_sha"] == head
                && p["merged_at"].is_string()
                && p["base"]["ref"] == "main"
        })
        .ok_or("No merged pull request")?;
    let number = pr["number"].as_u64().ok_or("Missing PR number")?;
    let sha = pr["head"]["sha"]
        .as_str()
        .filter(|s| oid(s))
        .ok_or("Missing PR head")?;
    Ok(matching_run(sha, base, tree, number, None, get)?.is_some())
}

fn requested(data: &Value, id: u64, head: &str) -> Result<bool> {
    let steps = successful_steps(data, "plan", id, 1, head)?;
    Ok(unique_step(steps, "Scope self-test") == Some(" (seed Lean)"))
}

pub fn seed_request() -> Result {
    let id: u64 = env::var("VERIFY_RUN_ID")?.parse()?;
    let data = api(&format!("actions/runs/{id}/attempts/1/jobs?per_page=100"))?;
    let seed = requested(&data, id, &git(&["rev-parse", "HEAD"])?)?;
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(env::var("GITHUB_OUTPUT")?)?;
    writeln!(file, "seed={seed}")?;
    Ok(())
}

fn require_pull_snapshot(dir: &Path, base: &str, head: &str, merge: &str) -> Result {
    if !oid(base) || !oid(head) || !oid(merge) {
        return Err("Missing or invalid pull request merge identity".into());
    }
    let commit = output(
        command("git")
            .current_dir(dir)
            .args(["cat-file", "commit", merge]),
    )?;
    if commit
        .lines()
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.strip_prefix("parent "))
        .eq([base, head])
    {
        Ok(())
    } else {
        Err(
            "Checked-out merge parents differ from the pull request; verify a fresh merge snapshot"
                .into(),
        )
    }
}

fn classify(
    dir: &Path,
    event: &str,
    draft: bool,
    (base, head, checkout): (&str, &str, &str),
    verified: bool,
    prior: impl FnOnce() -> Option<u64>,
) -> Result<Value> {
    let pull = event == "pull_request";
    let skip = ci_skip(event == "push", verified);
    let run = ci_run(pull && draft, skip);
    let paths = if ci_inspect(pull, run, skip) {
        if pull {
            require_pull_snapshot(dir, base, head, checkout)?;
            changed(dir, base, checkout).ok()
        } else if oid(base) && oid(head) {
            output(command("git").current_dir(dir).args([
                "merge-base",
                "--is-ancestor",
                base,
                head,
            ]))
            .ok()
            .and_then(|_| changed(dir, base, head).ok())
        } else {
            None
        }
    } else {
        None
    };
    let files = paths.as_deref().unwrap_or_default();
    let search = if pull { checkout } else { head };
    let docs = docs_only(
        pull,
        run,
        paths.is_some(),
        !files.is_empty(),
        run && independent(dir, search, files),
    );
    let seed = ci_seed(skip, paths.is_none() || files.iter().any(|p| lean(p)));
    let playwright = paths
        .as_ref()
        .filter(|_| pull)
        .map_or_else(|| "all".into(), |p| playwright_scope(dir, p));
    let mut plan = json!({
        "profile": if docs { "docs-only" } else { "full" },
        "run": run,
        "skip": skip,
        "seed": seed,
        "playwright": playwright
    });
    if pull
        && run
        && !docs
        && paths.is_some()
        && let Some(id) = prior()
    {
        plan["profile"] = json!("docs-only");
        plan["reused"] = json!(id);
    }
    Ok(plan)
}

pub fn plan() -> Result {
    let get = |key| env::var(key).unwrap_or_default();
    let event = get("CI_EVENT");
    let head = get("CI_HEAD_SHA");
    let checkout = git(&["rev-parse", "HEAD"])?;
    let tree = git(&["rev-parse", "--verify", "HEAD^{tree}"])?;
    let verified = if event == "push" && checkout == head {
        proof(&head, &get("CI_BASE_SHA"), &tree, api).unwrap_or_else(|e| {
            eprintln!("No matching verification ({e}). Running full CI.");
            false
        })
    } else {
        false
    };
    let base = get("CI_BASE_SHA");
    let mut result = classify(
        Path::new("."),
        &event,
        get("CI_DRAFT") == "true",
        (&base, &head, &checkout),
        verified,
        || {
            if get("GITHUB_RUN_ATTEMPT") != "1" {
                return None;
            }
            let number = get("CI_PR_NUMBER").parse().ok().filter(|n| *n > 0)?;
            let current = get("GITHUB_RUN_ID").parse().ok().filter(|n| *n > 0)?;
            matching_run(&head, &base, &tree, number, Some(current), api).unwrap_or_else(|e| {
                eprintln!("No reusable full run ({e}). Running full CI.");
                None
            })
        },
    )?;
    if let Some(id) = result["reused"].as_u64() {
        let reason = format!("Reusing passing run {id} for head {head} base {base} tree {tree}");
        println!("{reason}");
        if let Some(path) = env::var_os("GITHUB_STEP_SUMMARY") {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            writeln!(file, "{reason}")?;
        }
    }
    result["tree"] = json!(tree);
    result["parts"] = reuse::parts();
    println!("{result}");
    if let Some(path) = env::var_os("GITHUB_OUTPUT") {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        for (k, v) in result.as_object().unwrap() {
            writeln!(
                file,
                "{k}={}",
                v.as_str()
                    .map(String::from)
                    .unwrap_or_else(|| v.to_string())
            )?;
        }
    }
    Ok(())
}

fn require(jobs: &Value) -> Result {
    let plan = &jobs["plan"];
    if plan["result"] != "success" {
        return Err("Plan failed".into());
    }
    let outputs = &plan["outputs"];
    let run = outputs["execute"]
        .as_str()
        .ok_or("Missing run")?
        .parse::<bool>()?;
    let docs = match outputs["profile"].as_str() {
        Some("docs-only") => true,
        Some("full") => false,
        _ => return Err("Invalid profile".into()),
    };
    for (name, _) in SUITES {
        let status = &jobs[name]["result"];
        if !job_passes(
            run,
            docs,
            name == "docs",
            *status == "success",
            *status == "skipped",
        ) {
            return Err(format!("Unexpected {name} result {status}").into());
        }
    }
    Ok(())
}

pub fn aggregate() -> Result {
    require(&serde_json::from_str(&env::var("CI_NEEDS")?)?)
}

pub fn record() -> Result {
    let tree = git(&["rev-parse", "--verify", "HEAD^{tree}"])?;
    if tree != env::var("TREE")? {
        return Err("Checked-out tree differs from plan".into());
    }
    let checkout = git(&["rev-parse", "HEAD"])?;
    require_pull_snapshot(
        Path::new("."),
        &env::var("CI_BASE_SHA")?,
        &env::var("CI_HEAD_SHA")?,
        &checkout,
    )?;
    println!("Verified tree {tree}");
    Ok(())
}

fn deletions(mut caches: Vec<Value>, closed: impl Fn(u64) -> bool) -> Result<Vec<(u64, String)>> {
    caches.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    let (mut lean, mut deps) = (0, 0);
    let mut ids = Vec::new();
    for row in caches {
        let reference = row["ref"].as_str().ok_or("Invalid cache ref")?;
        let key = row["key"].as_str().ok_or("Invalid cache key")?;
        let id = row["id"].as_u64().ok_or("Invalid cache id")?;
        let bytes = row["size_in_bytes"].as_u64().ok_or("Invalid cache size")?;
        if !row["created_at"].is_string() {
            return Err("Missing cache timestamp".into());
        }
        let main = reference == "refs/heads/main";
        let pull = reference
            .strip_prefix("refs/pull/")
            .and_then(|s| s.strip_suffix("/merge"))
            .and_then(|n| n.parse().ok());
        let is_lean = key.starts_with("lean-");
        let is_deps = key.starts_with("rust-deps-");
        let newer = if is_lean { &mut lean } else { &mut deps };
        if prune_cache(main, is_lean, is_deps, pull.is_some_and(&closed), *newer) {
            ids.push((id, format!("{id} {key} {reference} {bytes} bytes")));
        }
        if main && (is_lean || is_deps) {
            *newer += 1;
        }
    }
    Ok(ids)
}

pub fn prune() -> Result {
    let repo = env::var("GITHUB_REPOSITORY")?;
    let mut caches = Vec::new();
    for page in 1..=100 {
        let response = api(&format!("actions/caches?per_page=100&page={page}"))?;
        let rows = response["actions_caches"]
            .as_array()
            .ok_or("Invalid cache list")?;
        caches.extend(rows.iter().cloned());
        let total = response["total_count"].as_u64().ok_or("Invalid total")?;
        if caches.len() as u64 == total {
            break;
        }
        if rows.is_empty() || page == 100 {
            return Err("Incomplete cache listing".into());
        }
    }
    let ids = deletions(caches, |n| {
        api(&format!("pulls/{n}")).is_ok_and(|p| p["state"] == "closed")
    })?;
    for (id, entry) in ids {
        println!("Delete {entry}");
        run(command("gh")
            .args([
                "api",
                "-X",
                "DELETE",
                &format!("repos/{repo}/actions/caches/{id}"),
            ])
            .stdout(Stdio::null()))?;
    }
    Ok(())
}

#[path = "ci_tests.rs"]
pub(super) mod tests;
