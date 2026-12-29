use super::reuse::{suite_jobs, workflow_cases};
use super::*;
use crate::provenance;

pub fn cases() -> Result {
    workflow_cases()?;
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let assets = dir.join("assets");
    fs::create_dir(&assets)?;
    assert!(crate::overlord::check_bundle(&assets).is_err());
    fs::write(assets.join("index-fixture.js"), "export default 1")?;
    crate::overlord::check_bundle(&assets)?;
    assert!(dashboard_fits(102400) && !dashboard_fits(102401));
    let git = |args: &[&str]| output(command("git").current_dir(dir).args(args));
    git(&["init", "-q"])?;
    git(&["config", "user.name", "Fixture"])?;
    git(&["config", "user.email", "ci@localhost"])?;
    git(&["config", "commit.gpgsign", "false"])?;
    let commit = |path: &str, content: &str| -> Result<String> {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, content)?;
        git(&["add", "."])?;
        git(&["commit", "-qm", "change"])?;
        git(&["rev-parse", "HEAD"])
    };
    let base = commit(
        "src/code.rs",
        "docs/design/reviews/input.md .github/ISSUE_TEMPLATE/Design.md",
    )?;
    let code = commit("src/new.rs", "code")?;
    let docs = commit("docs/design/reviews/Plain Notes.md", "text")?;
    let input = commit("docs/design/reviews/input.md", "contract")?;
    let spec = commit("crates/ac-docs/src/docs/spec/Rules.lean", "rules")?;
    let toolchain = commit("lean-toolchain", "toolchain")?;
    let other = commit("crates/ac-docs/src/docs/spec/readme.txt", "other")?;
    let tree = git(&["rev-parse", "HEAD^{tree}"])?;
    let merge = |base: &str, branch: &str| -> Result<String> {
        git(&["checkout", "--detach", base])?;
        git(&["merge", "--no-ff", "--no-edit", branch])?;
        git(&["rev-parse", "HEAD"])
    };
    git(&["checkout", "--detach", &code])?;
    let advanced = commit("src/advanced.rs", "other code")?;
    let docs_merge = merge(&advanced, &docs)?;
    let code_merge = merge(&base, &code)?;
    let input_merge = merge(&advanced, &input)?;
    let spec_merge = merge(&advanced, &spec)?;
    #[rustfmt::skip]
    let full_rows = [
        ("adr", &code, "docs/adr/New Decision.md", "A record used by the ADR corpus"),
        ("lookalike", &code, "docs/design/reviews-extra/Notes.md", "unknown folder"),
        ("data", &docs, "docs/design/reviews/index.json", "{}"),
        ("agent", &code, ".agents/example.yaml", "version: 1"),
        ("workflow", &code, ".github/workflows/verify.yml", "workflow"),
        ("template", &code, ".github/ISSUE_TEMPLATE/Design.md", "template"),
    ];
    let mut full_cases = Vec::new();
    for (name, root, path, content) in full_rows {
        git(&["checkout", "--detach", root])?;
        let id = commit(path, content)?;
        full_cases.push((name, id.clone(), merge(&advanced, &id)?));
    }
    git(&["checkout", "--detach", &code])?;
    let mixed = commit("src/consumer.rs", "changed code")?;
    let mixed_merge = merge(&advanced, &mixed)?;
    git(&["checkout", "--detach", &docs])?;
    let reader = commit(
        "src/read.rs",
        r#"fn main() { assert_eq!(include_str!("../docs/design/reviews/Plain Notes.md"), "text"); }"#,
    )?;
    let before = merge(&docs, &reader)?;
    git(&["checkout", "--detach", &docs])?;
    let prose = commit("docs/design/reviews/Plain Notes.md", "changed")?;
    let after = merge(&prose, &reader)?;
    reuse_cases(dir, &docs, &reader, &before, &prose, &after)?;
    let pull = |draft, a: &str, b: &str, checkout: &str| {
        classify(dir, "pull_request", draft, (a, b, checkout), false, || None)
    };
    #[rustfmt::skip]
    let pull_rows = [
        (true, &base, &code, &code_merge, "run", json!(false)),
        (false, &base, &code, &code_merge, "profile", json!("full")),
        (false, &advanced, &docs, &docs_merge, "profile", json!("docs-only")),
        (false, &advanced, &input, &input_merge, "profile", json!("full")),
        (false, &advanced, &mixed, &mixed_merge, "profile", json!("full")),
    ];
    for (draft, a, b, checkout, field, expected) in pull_rows {
        assert_eq!(pull(draft, a, b, checkout)?[field], expected);
    }
    for (name, id, merged) in &full_cases {
        assert_eq!(
            pull(false, &advanced, id, merged)?["profile"],
            "full",
            "{name}"
        );
    }
    assert_ne!(git(&["merge-base", &advanced, &docs])?, advanced);
    for (a, b, checkout) in [
        (&input, &docs, &docs_merge),
        (&code, &docs, &docs_merge),
        (&advanced, &docs, &docs),
        (&advanced, &input, &docs_merge),
    ] {
        assert!(pull(false, a, b, checkout).is_err());
    }
    assert!(pull(false, "bad", &docs, &docs_merge).is_err());
    assert_eq!(pull(false, &advanced, &spec, &spec_merge)?["seed"], false);
    git(&["update-ref", "refs/heads/synthetic", &docs_merge])?;
    let source = format!("file://{}", dir.display());
    let clone = |depth: &str| -> Result<tempfile::TempDir> {
        let target = tempfile::tempdir()?;
        output(
            command("git")
                .args([
                    "clone",
                    "--quiet",
                    "--depth",
                    depth,
                    "--branch",
                    "synthetic",
                    &source,
                ])
                .arg(target.path()),
        )?;
        Ok(target)
    };
    let profile_at = |path: &Path, checkout: &str| -> Result<Value> {
        classify(
            path,
            "pull_request",
            false,
            (&advanced, &docs, checkout),
            false,
            || unreachable!(),
        )
    };
    let shallow = clone("2")?;
    assert_eq!(
        profile_at(shallow.path(), &docs_merge)?["profile"],
        "docs-only"
    );
    let receipt = clone("1")?;
    require_pull_snapshot(receipt.path(), &advanced, &docs, &docs_merge)?;
    assert!(require_pull_snapshot(receipt.path(), &code, &docs, &docs_merge).is_err());
    assert_eq!(profile_at(receipt.path(), &docs_merge)?["profile"], "full");
    let push = |a: &str, b: &str, verified| {
        classify(dir, "push", false, (a, b, b), verified, || unreachable!())
    };
    assert_eq!(
        push(&base, &code, true)?,
        json!({"profile":"full","run":false,"skip":true,"seed":false,"playwright":"all"})
    );
    assert_eq!(push(&base, &spec, true)?["seed"], true);
    assert_eq!(push(&spec, &toolchain, true)?["seed"], true);
    assert_eq!(push(&toolchain, &other, true)?["seed"], false);
    assert_eq!(push(&base, &spec, false)?["seed"], false);
    assert_eq!(
        push(&code, &docs, false)?,
        json!({"profile":"full","run":true,"skip":false,"seed":false,"playwright":"all"})
    );
    assert_eq!(push("unknown", &other, true)?["seed"], true);
    assert_eq!(
        pull(false, &advanced, &docs, &docs_merge)?["playwright"],
        "none"
    );
    assert_eq!(
        pull(false, &advanced, &mixed, &mixed_merge)?["playwright"],
        "all"
    );
    let step = |name: &str| json!({"name":name,"status":"completed","conclusion":"success"});
    let marked = step("Scope self-test (seed Lean)");
    let mut response = json!({"total_count":1,"jobs":[{"name":"plan","run_id":8,
        "run_attempt":1,"head_sha":spec,"status":"completed","conclusion":"success","steps":[marked]}]});
    assert!(requested(&response, 8, &spec)?);
    assert!(requested(&response, 9, &spec).is_err());
    assert!(requested(&response, 8, &code).is_err());
    response["total_count"] = json!(2);
    assert!(requested(&response, 8, &spec).is_err());
    response["total_count"] = json!(1);
    response["jobs"][0]["status"] = json!("in_progress");
    assert!(requested(&response, 8, &spec).is_err());
    response["jobs"][0]["status"] = json!("completed");
    let failed =
        json!({"name":"Scope self-test (seed Lean)","status":"completed","conclusion":"failure"});
    for steps in [
        json!([]),
        json!([step("Scope self-test")]),
        json!([failed]),
        json!([{"name":"Scope self-test (seed Lean)","status":"in_progress","conclusion":"success"}]),
        json!([marked, marked]),
        json!([marked, failed]),
    ] {
        response["jobs"][0]["steps"] = steps;
        assert!(!requested(&response, 8, &spec)?);
    }
    response["jobs"][0]["run_attempt"] = json!(2);
    assert!(requested(&response, 8, &spec).is_err());
    let verify = |id: u64, number: u64, result: &str| {
        json!({"name":"Verify","event":"pull_request","head_sha":code,"id":id,"run_attempt":1,"status":"completed",
            "conclusion":result,"pull_requests":[{"number":number}]})
    };
    let green = verify(1, 7, "success");
    let failed = verify(2, 7, "failure");
    let foreign = verify(3, 8, "success");
    let pulls = json!([{"number":7,"merge_commit_sha":other,"merged_at":"now","base":{"ref":"main"},"head":{"sha":code}}]);
    let read = |page: Value, attempt: u64, seen: &str, stamp: &str| {
        proof(&other, &base, &tree, |path| {
            if path.starts_with("pulls?") {
                return Ok(pulls.clone());
            }
            if path.starts_with("actions/workflows/verify.yml/runs?") {
                return Ok(page.clone());
            }
            let id = if path == "actions/runs/3/jobs?per_page=100" {
                3
            } else if path == "actions/runs/1/jobs?per_page=100" {
                1
            } else {
                return Err("Unexpected GitHub call".into());
            };
            let recorded = if id == 3 {
                format!("Record tree for PR #8 base {base} merge {other}")
            } else {
                stamp.to_owned()
            };
            Ok(
                json!({"total_count":1,"jobs":[{"name":"verify","conclusion":"success",
                    "run_id":id,"status":"completed",
                    "run_attempt":attempt,"head_sha":code,"steps":[
                    step(&format!("Verified tree {seen}")),step(&recorded)
                ]}]}),
            )
        })
    };
    let page =
        |runs: Value| json!({"total_count":runs.as_array().unwrap().len(),"workflow_runs":runs});
    let probe = |runs, seen: &str, stamp: &str| read(page(runs), 1, seen, stamp);
    let stamp = format!("Record tree for PR #7 base {base} merge {other}");
    let ok = |runs: Value, seen: &str, stamp: &str| assert!(probe(runs, seen, stamp).unwrap());
    let bad = |runs: Value, seen: &str, stamp: &str| assert!(!probe(runs, seen, stamp).unwrap());
    let fail = |runs: Value, seen: &str, stamp: &str| assert!(probe(runs, seen, stamp).is_err());
    ok(json!([green]), &tree, &stamp);
    let partial = json!({"total_count":2,"workflow_runs":[green]});
    assert!(read(partial, 1, &tree, &stamp).is_err());
    for key in ["id", "name", "head_sha", "event"] {
        let mut incomplete = failed.clone();
        incomplete.as_object_mut().unwrap().remove(key);
        fail(json!([incomplete, green]), &tree, &stamp);
    }
    for id in [0, 1] {
        fail(json!([verify(id, 7, "failure"), green]), &tree, &stamp);
    }
    let mut rerun = green.clone();
    rerun["run_attempt"] = json!(2);
    fail(json!([rerun]), &tree, &stamp);
    assert!(read(page(json!([rerun])), 2, &tree, &stamp)?);
    bad(json!([green]), &base, &stamp);
    bad(json!([green]), "", &stamp);
    bad(json!([green, failed]), &tree, &stamp);
    bad(json!([foreign, failed, green]), &tree, &stamp);
    let mut pending = failed.clone();
    pending["status"] = json!("in_progress");
    pending["conclusion"] = Value::Null;
    bad(json!([green, pending, foreign]), &tree, &stamp);
    pending["pull_requests"] = json!([]);
    bad(json!([green, pending]), &tree, &stamp);
    pending["pull_requests"] = json!([{}]);
    bad(json!([green, pending]), &tree, &stamp);
    ok(json!([foreign, green]), &tree, &stamp);
    bad(json!([green]), &tree, "");
    bad(json!([green]), &tree, &stamp.replace("#7", "#8"));
    bad(json!([green]), &tree, &stamp.replace(&base, &code));
    let other_base = stamp.replace(&other, &"A".repeat(40));
    bad(json!([green]), &tree, &other_base);
    let mut detached = green.clone();
    detached["pull_requests"] = json!([]);
    ok(json!([detached]), &tree, &stamp);
    bad(json!([detached]), &tree, &stamp.replace("#7", "#8"));
    fail(json!([]), &tree, &stamp);
    let mut jobs =
        json!({"plan":{"result":"success","outputs":{"profile":"full","execute":"true"}}});
    for name in ["formal", "rust", "web", "docs"] {
        jobs[name] = json!({"result":"success"});
    }
    require(&jobs)?;
    jobs["rust"]["result"] = json!("skipped");
    assert!(require(&jobs).is_err());
    jobs["plan"]["outputs"]["profile"] = json!("docs-only");
    require(&jobs)?;
    jobs["docs"]["result"] = json!("failure");
    assert!(require(&jobs).is_err());
    #[rustfmt::skip]
    let cache_keys = ["lean-c", "lean-b", "lean-a", "rust-deps-b", "rust-deps-a", "other", "pr", "pr", "pr"];
    let caches = cache_keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let reference = if i < 6 { "refs/heads/main".into() } else { format!("refs/pull/{i}/merge") };
            json!({"key":key,"id":i,"ref":reference,"size_in_bytes":5,"created_at":format!("{}",9-i)})
        })
        .collect();
    let removed: Vec<_> = deletions(caches, |pr| pr == 7)?
        .iter()
        .map(|row| row.0)
        .collect();
    assert_eq!(removed, [2, 4, 7]);
    let vendor = dir.join("vendor/overlord/src");
    fs::create_dir_all(&vendor)?;
    fs::write(vendor.join("lib.rs"), "one")?;
    let dist = dir.join("vendor/overlord/web/dist");
    fs::create_dir_all(dist.join("assets"))?;
    fs::write(dist.join("index.html"), "html")?;
    fs::write(dist.join("assets/a.js"), "one")?;
    let source = provenance::source_hash(dir).ok_or("No provenance source hash")?;
    provenance::write_stamp(dir).ok_or("Could not stamp provenance")?;
    assert_eq!(provenance::verified_source(dir), Some(source.clone()));
    fs::write(vendor.join("lib.rs"), "two")?;
    assert_eq!(provenance::verified_source(dir), None);
    assert_eq!(provenance::write_stamp_unchanged(dir, &source), None);
    fs::write(vendor.join("lib.rs"), "one")?;
    assert!(provenance::write_stamp_unchanged(dir, &source).is_some());
    assert_eq!(provenance::verified_source(dir), Some(source));
    fs::write(dist.join("assets/a.js"), "new")?;
    assert_eq!(provenance::verified_source(dir), None);
    Ok(())
}

fn reuse_cases(
    dir: &Path,
    base: &str,
    head: &str,
    before: &str,
    moved: &str,
    after: &str,
) -> Result {
    let tree = |rev: &str| {
        output(
            command("git")
                .current_dir(dir)
                .args(["rev-parse", &format!("{rev}^{{tree}}")]),
        )
    };
    let old = tree(before)?;
    let new = tree(after)?;
    let step = |name: String| json!({"name":name,"status":"completed","conclusion":"success"});
    let job = |name: &str| json!({"name":name,"run_id":5,"run_attempt":1,"head_sha":head,"status":"completed","conclusion":"success"});
    let mut verify = job("verify");
    verify["steps"] = json!([
        step(format!("Verified tree {old}")),
        step(format!("Record tree for PR #7 base {base} merge {before}"))
    ]);
    let mut jobs = vec![verify];
    jobs.extend(suite_jobs().map(|name| job(&name)));
    let check = |base: &str, tree: &str, jobs: &[Value]| {
        matching_run(head, base, tree, 7, Some(9), |path| {
            if path.starts_with("actions/workflows/verify.yml/runs?") {
                let run = |id, status: &str| json!({"name":"Verify","event":"pull_request","head_sha":head,"id":id,"run_attempt":1,"status":status,"conclusion":"success","pull_requests":[{"number":7}]});
                Ok(
                    json!({"total_count":2,"workflow_runs":[run(9,"in_progress"),run(5,"completed")]}),
                )
            } else {
                assert_eq!(path, "actions/runs/5/jobs?per_page=100");
                Ok(json!({"total_count":jobs.len(),"jobs":jobs}))
            }
        })
    };
    let plan = |base, merge, tree, draft| {
        classify(
            dir,
            "pull_request",
            draft,
            (base, head, merge),
            false,
            || check(base, tree, &jobs).unwrap(),
        )
    };
    assert_eq!(plan(base, before, &old, false)?["profile"], "docs-only");
    assert_eq!(plan(base, before, &old, false)?["reused"], 5);
    assert_eq!(plan(base, before, &old, true)?["run"], false);
    assert_eq!(check(base, &new, &jobs)?, None);
    assert_eq!(check(moved, &old, &jobs)?, None);
    assert_eq!(plan(moved, after, &new, false)?["profile"], "full");
    assert_eq!(check(moved, &new, &jobs)?, None);
    for i in 1..jobs.len() {
        jobs[i]["conclusion"] = json!("skipped");
        assert!(check(base, &old, &jobs).is_err());
        jobs[i]["conclusion"] = json!("success");
    }
    Ok(())
}
