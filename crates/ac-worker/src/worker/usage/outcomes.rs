//! Acceptance dates come from the journal. A completed landing confirms
//! installation of that report, but does not date it or classify a user benefit.
use super::{Connection, Path, Result, Value, json, rules, storage};
use crate::{journal::oid, task_time::timestamp};
use std::collections::{HashMap, HashSet};

pub type Installed = HashMap<(String, String), (String, bool)>;
pub type Installs = fn(&Connection) -> Result<Installed>;

pub(super) fn read(root: &Path, installs: Installs, since: u64, now: u64) -> Result<Vec<Value>> {
    #[cfg(test)]
    super::test_hooks::observe(root, "outcomes::read");
    let db = storage::read_database(&root.join("journal.sqlite3"))?;
    let mains = crate::lifecycle::Mains::read(&db)?;
    outcomes(&db, &mains, &installs(&db)?, since, now)
}

fn consumer_evidence(assessment: &Value) -> (bool, Option<String>) {
    let mut confirmed = false;
    let mut named = None;
    for entry in assessment["evidence"].as_array().into_iter().flatten() {
        let reference = entry["reference"].as_str().unwrap_or_default().trim();
        let observation = entry["observation"].as_str().unwrap_or_default().trim();
        if reference.is_empty() || observation.is_empty() {
            continue;
        }
        confirmed = true;
        if let Some(name) = reference.strip_prefix("ac:product:") {
            let name = name.trim();
            if !name.is_empty() {
                named = Some(name.to_owned());
            }
        }
    }
    (confirmed, named)
}

fn load_passing_gates(db: &Connection) -> Result<HashSet<String>> {
    let mut stmt =
        db.prepare("SELECT DISTINCT report FROM workspace_report_gates WHERE status='pass'")?;
    let mut rows = stmt.query([])?;
    let mut gates = HashSet::new();
    while let Some(row) = rows.next()? {
        if let Some(report) = row.get::<_, Option<String>>(0)? {
            gates.insert(report);
        }
    }
    Ok(gates)
}

fn outcomes(
    db: &Connection,
    mains: &crate::lifecycle::Mains,
    installs: &Installed,
    since: u64,
    now: u64,
) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(
        "SELECT id,document->>'$.assessments[#-1].recorded_at',document FROM tasks WHERE document->>'$.state.phase'='accepted'",
    )?;
    let mut rows = stmt.query([])?;
    let mut order = Vec::new();
    while let Some(row) = rows.next()? {
        if let Some(instant) = row
            .get::<_, Option<String>>(1)?
            .as_deref()
            .and_then(timestamp)
            && let Ok(at) = u64::try_from(instant.unix_timestamp_nanos() / 1_000_000)
            && at <= now
        {
            order.push((
                instant,
                at,
                row.get::<_, String>(0)?,
                row.get::<_, String>(2)?,
            ));
        }
    }
    if !order.iter().any(|(_, at, _, _)| *at >= since) {
        return Ok(Vec::new());
    }
    order.sort_unstable_by(|a, b| (&a.0, &a.2).cmp(&(&b.0, &b.2)));
    let passing_gates = load_passing_gates(db)?;
    let mut task_repos = crate::repositories::TaskRepositories::new();
    let mut deliveries: HashMap<(String, String), String> = HashMap::new();
    let mut names: HashMap<(String, String), String> = HashMap::new();
    let mut results = Vec::new();
    for (_, at, _, raw) in order {
        let task: Value = serde_json::from_str(&raw)?;
        let assessments = task["assessments"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let Some(a) = assessments.last().filter(|a| a["verdict"] == "accept") else {
            continue;
        };
        let id = task["id"].as_str().ok_or("missing task")?;
        let report = a["report"].as_str().unwrap_or_default();
        let r = task["reports"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["id"] == report)
            .unwrap_or(&Value::Null);
        let revision = task["revisions"]
            .as_array()
            .and_then(|revs| revs.last())
            .unwrap_or(&Value::Null);
        // The judge held the task's seat, which follows the main role (Lean `seated`).
        let accepted = a["consumer"].as_str().is_some_and(|judge| {
            mains.seated(judge, revision["consumer"].as_str().unwrap_or_default())
        });
        let commit = r["commit"].as_str().unwrap_or_default();
        let linked = task["latest_report"] == report && oid(commit);
        let landing = installs.get(&(id.to_owned(), report.to_owned()));
        let installed = landing.is_some() && linked;
        let reviewed = landing.is_some_and(|(head, receipt)| *receipt && oid(head));
        let head = landing.map_or("", |(h, _)| h);
        let passed = passing_gates.contains(report);
        let product = task_repos.resolve(db, &task)?;
        let (consumer_confirmed, named) = consumer_evidence(a);
        let commit_key = (product.clone(), commit.to_owned());
        let head_key = (product.clone(), head.to_owned());
        let name_key = named.as_ref().map(|name| (product.clone(), name.clone()));
        let duplicate_of = deliveries
            .get(&commit_key)
            .or_else(|| deliveries.get(&head_key))
            .or_else(|| name_key.as_ref().and_then(|key| names.get(key)))
            .cloned();
        let unique = duplicate_of.is_none();
        let known_product = product != "unknown";
        let qualifies = |unique| {
            rules::verified_change(
                known_product,
                accepted,
                linked,
                reviewed,
                passed,
                consumer_confirmed,
                unique,
            )
        };
        let counted = qualifies(unique);
        let named_change = rules::named_change(counted, named.is_some());
        if qualifies(true) {
            let owner = duplicate_of.as_deref().unwrap_or(id);
            deliveries
                .entry(commit_key)
                .or_insert_with(|| owner.to_owned());
            deliveries
                .entry(head_key)
                .or_insert_with(|| owner.to_owned());
            if let Some(key) = name_key {
                names.entry(key).or_insert_with(|| owner.to_owned());
            }
        }
        let reason = if counted {
            None
        } else if !accepted {
            Some("consumer_not_seated")
        } else if !linked {
            Some("report_not_linked")
        } else if !installed {
            Some("not_installed")
        } else if !reviewed {
            Some("review_unconfirmed")
        } else if !passed {
            Some("gate_not_passed")
        } else if !known_product {
            Some("product_unknown")
        } else if !consumer_confirmed {
            Some("consumer_evidence_missing")
        } else {
            Some("duplicate_change")
        };
        if at >= since {
            results.push(json!({
                "task":id,"product":product,"at":at,"counted":counted,
                "installed":installed,"reviewed":reviewed,"passed":passed,
                "evidence":consumer_confirmed,"named":named_change,
                "reason":reason,"duplicate_of":duplicate_of,
                "rejections":assessments.iter().filter(|a|a["verdict"]=="reject").count()
            }));
        }
    }
    results.reverse();
    Ok(results)
}

#[test]
fn an_accepted_change_counts_once_by_commit_head_or_name_and_says_why_not_otherwise() -> Result<()>
{
    let db = Connection::open_in_memory()?;
    db.execute_batch(
        "CREATE TABLE tasks(id,document);
        CREATE TABLE workspace_report_gates(report,status);",
    )?;
    let change = "ac:product:first";
    let (duplicate, first) = (Some("duplicate_change"), Some("change"));
    let rows = [
        ("missing", "01", 1, 101, change, Some("not_installed"), None),
        ("change", "02", 2, 102, change, None, None),
        ("name", "02.500", 3, 103, change, duplicate, first),
        ("commit", "03", 2, 104, "review", duplicate, first),
        ("retried", "04", 104, 105, "review", duplicate, first),
        ("head", "05", 6, 102, "review", duplicate, first),
        ("plain", "06", 7, 107, "review", None, None),
        (
            "repeat",
            "06.500",
            7,
            116,
            "review",
            duplicate,
            Some("plain"),
        ),
        (
            "unproven",
            "07",
            8,
            108,
            "",
            Some("consumer_evidence_missing"),
            None,
        ),
        (
            "unlinked",
            "08",
            9,
            109,
            "ac:product:unlinked",
            Some("report_not_linked"),
            None,
        ),
        (
            "nowhere",
            "09",
            10,
            110,
            "ac:product:unknown",
            Some("product_unknown"),
            None,
        ),
        (
            "unreviewed",
            "10",
            11,
            111,
            "review",
            Some("review_unconfirmed"),
            None,
        ),
        (
            "ungated",
            "11",
            12,
            112,
            "review",
            Some("gate_not_passed"),
            None,
        ),
        (
            "successor",
            "12",
            13,
            113,
            "review",
            Some("consumer_not_seated"),
            None,
        ),
        ("later", "14", 14, 114, "review", None, None),
        ("cancelled", "12", 15, 115, "review", None, None),
    ];
    let mut installs = Installed::new();
    for (task, second, commit, head, reference, ..) in rows {
        let report = format!("r-{task}");
        let document = json!({
            "id":task, "repository":if task == "nowhere" { "unknown" } else { "app" },
            "state":{"phase":if task == "cancelled" { task } else { "accepted" }},
            "latest_report":if task == "unlinked" { "another" } else { &report },
            "revisions":[{"consumer":"buyer"}],
            "reports":[{"id":report,"commit":format!("{commit:040x}")}],
            "assessments":[
                {"consumer":"buyer","report":report,"recorded_at":"1970-01-01T00:00:00Z","verdict":"reject","evidence":[]},
                {"consumer":if task == "successor" { task } else { "buyer" },"report":report,"verdict":"accept",
                 "recorded_at":format!("1970-01-01T00:00:{second}Z"),"evidence":[{"reference":reference,"observation":"confirmed"}]}
            ]
        });
        if task != "missing" {
            let landed = (format!("{head:040x}"), task != "unreviewed");
            installs.insert((task.to_owned(), report.clone()), landed);
        }
        let gate = if task == "ungated" { "fail" } else { "pass" };
        db.execute(
            "INSERT INTO tasks VALUES(?,?)",
            [task, &document.to_string()],
        )?;
        db.execute(
            "INSERT INTO workspace_report_gates VALUES(?,?)",
            [&report, gate],
        )?;
    }
    let mut mains = crate::lifecycle::Mains::default();
    let mut all = outcomes(&db, &mains, &installs, 0, 13_000)?;
    assert_eq!(
        outcomes(&db, &mains, &installs, 2_500, 13_000)?,
        all[..all.len() - 2]
    );
    all.reverse();
    assert_eq!(all.len(), rows.len() - 2);
    for (outcome, (task, .., reason, original)) in all.iter().zip(rows) {
        assert_eq!(outcome["task"], task);
        assert_eq!(outcome["reason"], json!(reason), "{task}");
        assert_eq!(outcome["counted"], reason.is_none(), "{task}");
        assert_eq!(outcome["duplicate_of"], json!(original), "{task}");
        assert_eq!(outcome["named"], task == "change", "{task}");
        assert_eq!(outcome["evidence"], task != "unproven", "{task}");
        let installed = !["missing", "unlinked"].contains(&task);
        assert_eq!(outcome["installed"], installed, "{task}");
        let reviewed = !["missing", "unreviewed"].contains(&task);
        assert_eq!(outcome["reviewed"], reviewed, "{task}");
        assert_eq!(outcome["passed"], task != "ungated", "{task}");
        assert_eq!(outcome["rejections"], 1, "{task}");
    }
    let held = ["buyer".to_owned(), "successor".to_owned()];
    mains.held.extend(held);
    assert_eq!(
        outcomes(&db, &mains, &installs, 12_000, 13_000)?[0]["counted"],
        true
    );
    Ok(())
}

#[test]
fn outcomes_query_count_is_bounded_independent_of_total_accepted_tasks() -> Result<()> {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let measure = |total: usize, cancelled: usize, since: u64| -> Result<(Vec<Value>, usize)> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE tasks(id TEXT PRIMARY KEY, document TEXT);
             CREATE TABLE workspace_report_gates(report TEXT, status TEXT);
             CREATE TABLE missions(id TEXT PRIMARY KEY, document TEXT);
             INSERT INTO missions VALUES('m1', '{\"id\":\"m1\",\"repository\":\"app\"}');
             INSERT INTO missions VALUES('m2', '{\"id\":\"m2\"}');",
        )?;
        let mut installs = Installed::new();
        for i in 0..total {
            let id = format!("t-{i:04}");
            let report = format!("r-{i:04}");
            let tail = total - i;
            let sec = if tail > 3 { i + 1 } else { 10_000 + (3 - tail) };
            let dt = time::OffsetDateTime::from_unix_timestamp(sec as i64)
                .unwrap()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap();
            let mut doc = json!({
                "id": id,
                "mission": if tail == 1 { "m2" } else { "m1" },
                "state": {"phase": "accepted"},
                "latest_report": report,
                "revisions": [{"consumer": "buyer"}],
                "reports": [{"id": report, "commit": format!("{:040x}", i + 1)}],
                "assessments": [{
                    "consumer": "buyer",
                    "report": report,
                    "verdict": "accept",
                    "recorded_at": dt,
                    "evidence": [{"reference": "review", "observation": "ok"}]
                }]
            });
            if tail == 3 {
                doc["repository"] = json!("direct");
            }
            db.execute("INSERT INTO tasks VALUES(?, ?)", [&id, &doc.to_string()])?;
            db.execute(
                "INSERT INTO workspace_report_gates VALUES(?, 'pass')",
                [&report],
            )?;
            installs.insert((id, report), (format!("{:040x}", i + 100_000), true));
        }
        for i in 0..cancelled {
            let id = format!("c-{i:04}");
            let doc = json!({"id": id, "mission": "m1", "state": {"phase": "cancelled"}});
            db.execute("INSERT INTO tasks VALUES(?, ?)", [&id, &doc.to_string()])?;
        }

        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        db.create_scalar_function(
            "count_query",
            0,
            rusqlite::functions::FunctionFlags::empty(),
            move |_| {
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(1i64)
            },
        )?;
        db.execute_batch(
            "CREATE TEMP VIEW tasks AS WITH tick AS MATERIALIZED (SELECT count_query()) SELECT t.id, t.document FROM main.tasks t JOIN tick;
             CREATE TEMP VIEW workspace_report_gates AS WITH tick AS MATERIALIZED (SELECT count_query()) SELECT g.report, g.status FROM main.workspace_report_gates g JOIN tick;
             CREATE TEMP VIEW missions AS WITH tick AS MATERIALIZED (SELECT count_query()) SELECT m.id, m.document FROM main.missions m JOIN tick;",
        )?;

        let mains = crate::lifecycle::Mains::default();
        let rows = outcomes(&db, &mains, &installs, since, 20_000_000)?;
        Ok((rows, count.load(Ordering::Relaxed)))
    };

    let (small_rows, small_queries) = measure(10, 0, 9_000_000)?;
    let (large_rows, large_queries) = measure(200, 200, 9_000_000)?;
    let (empty_rows, empty_queries) = measure(200, 200, 15_000_000)?;

    let expected = |base: usize| {
        vec![
            json!({"task":format!("t-{:04}", base + 2),"product":"ac","at":10_002_000,"counted":true,"installed":true,"reviewed":true,"passed":true,"evidence":true,"named":false,"reason":null,"duplicate_of":null,"rejections":0}),
            json!({"task":format!("t-{:04}", base + 1),"product":"app","at":10_001_000,"counted":true,"installed":true,"reviewed":true,"passed":true,"evidence":true,"named":false,"reason":null,"duplicate_of":null,"rejections":0}),
            json!({"task":format!("t-{:04}", base),"product":"direct","at":10_000_000,"counted":true,"installed":true,"reviewed":true,"passed":true,"evidence":true,"named":false,"reason":null,"duplicate_of":null,"rejections":0}),
        ]
    };
    assert_eq!(small_rows, expected(7));
    assert_eq!(large_rows, expected(197));
    assert!(empty_rows.is_empty());
    assert_eq!(small_queries, 3);
    assert_eq!(large_queries, 3);
    assert_eq!(empty_queries, 1);
    Ok(())
}
