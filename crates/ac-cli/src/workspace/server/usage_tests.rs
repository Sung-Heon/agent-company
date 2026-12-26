use crate::{
    storage,
    workspace::{
        Result,
        landing::board::installs,
        store,
        worker::{this_machine::now_ms, usage::report},
    },
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

fn summarize(root: &Path, hours: u64) -> Result<Value> {
    report(root, root, hours, None, installs)
}

fn ledger(root: &Path) -> Result<Connection> {
    Ok(storage::database(&root.join("usage.sqlite3"))?)
}

/// A journal written by real requests, so receipts and grant records carry their own times.
fn journal(root: &Path) -> impl Fn(&str, Value) -> Value + '_ {
    move |key, command| {
        let request =
            serde_json::from_value(json!({"actor":"commander","key":key,"command":command}))
                .unwrap();
        store::apply(root, &request, "authenticated_workspace").unwrap()
    }
}

fn register(apply: &impl Fn(&str, Value) -> Value, sessions: &[(&str, &str, &str)]) {
    for (id, engine, provider) in sessions {
        apply(
            &format!("register-{id}"),
            json!({"operation":"register","session":id,"engine":engine,"provider_session":provider,"label":id}),
        );
    }
}

fn source(root: &Path) -> Value {
    journal(root)(
        "intent",
        json!({"operation":"discuss","target":{"kind":"main"},"body":"Track usage by role.","session":null}),
    );
    let db = storage::read_database(&root.join("journal.sqlite3")).unwrap();
    let digest: String = db
        .query_row(
            "SELECT digest FROM workspace_comments WHERE id='intent'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    json!({"session":"ac.workspace","event":"intent","snapshot":digest})
}

fn grant(apply: &impl Fn(&str, Value) -> Value, source: &Value, session: &str) {
    apply(
        &format!("{session}-grant"),
        json!({"operation":"grant","session":session,"scope":{"kind":"company"},"capabilities":["work"],"source":source,"reason":"Fixture work"}),
    );
}

fn bind(apply: &impl Fn(&str, Value) -> Value, commission: &str, generation: u64, session: &str) {
    apply(
        &format!("bind-{commission}-{session}"),
        json!({"operation":"bind","commission":commission,"generation":generation,"session":session,"reason":"Fixture handoff","evidence":[{"reference":"fixture","observation":"Registered and enrolled."}]}),
    );
}

fn commission(apply: &impl Fn(&str, Value) -> Value, source: &Value, id: &str, sessions: &[&str]) {
    apply(
        id,
        json!({"operation":"commission","role":"main","sessions":sessions,"scope":{"kind":"company"},"capabilities":["manage"],"source":source,"reason":"Fixture main"}),
    );
}

fn stamp() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap()
}

fn codex(root: &Path, edges: &str) -> Result<Connection> {
    fs::create_dir(root.join(".codex"))?;
    let threads = storage::database(&root.join(".codex/state_5.sqlite"))?;
    threads.execute_batch(&format!(
        "CREATE TABLE threads(id,rollout_path);
        CREATE TABLE thread_spawn_edges(parent_thread_id,child_thread_id);
        INSERT INTO thread_spawn_edges VALUES {edges};"
    ))?;
    Ok(threads)
}

fn rollout(threads: &Connection, root: &Path, id: &str, lines: &[Value]) -> Result<()> {
    let path = root.join(id);
    threads.execute(
        "INSERT INTO threads VALUES(?,?)",
        params![id, path.to_str()],
    )?;
    let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
    Ok(fs::write(path, lines)?)
}

#[test]
fn registered_sources_replay_and_partial_tail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let apply = journal(root);
    register(
        &apply,
        &[
            ("leader", "codex", "parent"),
            ("copy", "codex", "parent"),
            ("registered", "codex", "child"),
            ("worker", "claude", "worker"),
            ("remote", "claude", "absent"),
            ("other", "opencode", "open"),
        ],
    );
    let source = source(root);
    commission(&apply, &source, "main", &["leader", "copy"]);
    bind(&apply, "main", 0, "leader");
    grant(&apply, &source, "worker");
    grant(&apply, &source, "registered");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let threads = codex(root, "('parent','child')")?;
    let stamp = stamp();
    let count = |input: u64| json!({"timestamp":stamp,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":input,"cached_input_tokens":60,"cache_write_input_tokens":10,"output_tokens":7}}}});
    for id in ["parent", "child"] {
        let meta = json!({"type":"session_meta","payload":{"id":id,"model_provider":"openai"}});
        let turn = json!({"type":"turn_context","payload":{"model":"a"}});
        rollout(&threads, root, id, &[meta, turn, count(100)])?;
    }
    let project = root.join(".claude/projects/test");
    fs::create_dir_all(&project)?;
    let claude = |output: u64| json!({"timestamp":stamp,"sessionId":"worker","requestId":"private","type":"assistant","message":{"id":"private","content":"private","model":"b","usage":{"input_tokens":2,"cache_read_input_tokens":5,"cache_creation_input_tokens":3,"output_tokens":output}}});
    fs::write(
        project.join("worker.jsonl"),
        format!("{}\n{}\n", claude(1), claude(9)),
    )?;
    let open = root.join(".local/share/opencode");
    fs::create_dir_all(&open)?;
    let messages = storage::database(&open.join("opencode.db"))?;
    messages.execute_batch("CREATE TABLE session(id,parent_id);INSERT INTO session VALUES('open',NULL); CREATE TABLE message(id,session_id,time_updated,data);")?;
    messages.execute("INSERT INTO message VALUES('private','open',?,?)",params![now_ms() as i64,json!({"role":"assistant","providerID":"test","modelID":"c","tokens":{"input":3,"output":4}}).to_string()])?;
    let read = || summarize(root, 24);
    let initial = read()?;
    assert_eq!(initial["coverage"]["claude"], json!([2, 1, 0]));
    assert!(!initial.to_string().contains("private"));
    let mut log = fs::OpenOptions::new()
        .append(true)
        .open(root.join("parent"))?;
    write!(
        log,
        "{}\n{}\n{}\n{}",
        count(140),
        count(100),
        count(140),
        count(150)
    )?;
    let current = read()?;
    let groups = current["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 4);
    let role = |name: &str| groups.iter().find(|g| g["role"] == name).unwrap();
    assert_eq!(role("main")["input"], 70);
    assert_eq!(role("main")["noncached"], 80);
    assert_eq!(role("subagent")["input"], 30);
    assert_eq!(role("subagent")["owner"], "main");
    assert_eq!(role("worker")["output"], 9);
    assert_eq!(role("worker")["noncached"], 5);
    assert!(role("unknown")["write"].is_null());
    assert_eq!(read()?["groups"], current["groups"]);
    writeln!(log)?;
    assert_eq!(read()?["groups"][0]["input"], 80);
    let mut bad = count(160);
    bad["timestamp"] = json!("invalid");
    writeln!(log, "{bad}")?;
    assert_eq!(read()?["groups"][0]["input"], 80);
    writeln!(
        log,
        "{}\n{}\ninvalid\n{}\n{}",
        count(180),
        count(182),
        count(190),
        count(193)
    )?;
    assert_eq!(read()?["groups"][0]["input"], 85);
    Ok(())
}

#[test]
fn observed_overlord_response_reaches_the_report_without_identifiers() -> Result<()> {
    use std::io::{BufRead, BufReader};
    let root = tempfile::tempdir()?;
    store::initialize(root.path())?;
    let server = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", server.local_addr()?);
    let now = now_ms();
    let handle = std::thread::spawn(move || {
        for (at, remaining) in [(now - 2000, 52), (now - 1000, 50), (now - 1000, 50)] {
            let (mut stream, _) = server.accept().unwrap();
            let mut input = BufReader::new(&stream).lines();
            assert_eq!(input.next().unwrap().unwrap(), "GET /api/quotas HTTP/1.1");
            for line in input {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let data=json!({"accounts":[{"provider":"codex","id":"private-account",
                "updated_at":at,"windows":[{"label":"7d","remaining":remaining,"resets_at":now/1000+3600}]}]}).to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                data.len(),
                data
            )
            .unwrap();
        }
    });
    report(root.path(), root.path(), 24, Some(&url), installs)?;
    let writer = ledger(root.path())?;
    writer.execute_batch("BEGIN IMMEDIATE")?;
    let saved = report(root.path(), root.path(), 1, Some(&url), installs)?;
    assert_eq!(saved["refreshBlocked"], true);
    assert_eq!(saved["weekly"][0]["used"], 48.0);
    assert!(saved["weekly"][0]["delta"].is_null());
    writer.execute_batch("ROLLBACK")?;
    let result = report(root.path(), root.path(), 1, Some(&url), installs)?;
    handle.join().unwrap();
    assert_eq!(result["refreshBlocked"], false);
    assert_eq!(result["weekly"][0]["delta"], 2.0);
    assert!(!result.to_string().contains("private-account"));
    Ok(())
}

/// Roles are the tenure or grant held at each event's time: enrollment alone,
/// a revoked grant and a revoked commission hold none, and a handoff moves Main.
#[test]
fn roles_follow_bindings_and_grants_at_each_event() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let apply = journal(root);
    register(
        &apply,
        &[
            ("a", "claude", "pa"),
            ("a-copy", "claude", "pa"),
            ("b", "claude", "pb"),
            ("c", "claude", "pc"),
            ("d", "claude", "pd"),
        ],
    );
    let source = source(root);
    commission(&apply, &source, "first", &["a", "a-copy", "b", "d"]);
    bind(&apply, "first", 0, "a");
    grant(&apply, &source, "b");
    grant(&apply, &source, "c");
    let project = root.join(".claude/projects/test");
    fs::create_dir_all(project.join("pa/subagents"))?;
    let mut n = 0;
    let mut say = |file: &Path, session: &str, output: u64| -> Result<()> {
        std::thread::sleep(std::time::Duration::from_millis(3));
        n += 1;
        let stamp = stamp();
        let line = json!({"timestamp":stamp,"sessionId":session,"requestId":format!("r{n}"),"type":"assistant",
            "message":{"id":format!("m{n}"),"model":"b","usage":{"input_tokens":0,"output_tokens":output}}});
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?;
        writeln!(log, "{line}")?;
        std::thread::sleep(std::time::Duration::from_millis(3));
        Ok(())
    };
    let log = |p: &str| project.join(format!("{p}.jsonl"));
    say(&log("pa"), "pa", 1)?;
    say(&log("pb"), "pb", 10)?;
    say(&log("pc"), "pc", 100)?;
    say(&log("pd"), "pd", 1000)?;
    say(&project.join("pa/subagents/x.jsonl"), "pa", 10000)?;
    let totals = || -> Result<BTreeMap<(String, String), u64>> {
        let mut out = BTreeMap::new();
        for g in summarize(root, 1)?["groups"].as_array().unwrap() {
            *out.entry((
                g["role"].as_str().unwrap().to_owned(),
                g["owner"].as_str().unwrap().to_owned(),
            ))
            .or_default() += g["output"].as_u64().unwrap();
        }
        Ok(out)
    };
    let key = |r: &str, o: &str| (r.to_owned(), o.to_owned());
    assert_eq!(
        totals()?,
        BTreeMap::from([
            (key("main", "main"), 1),
            (key("subagent", "main"), 10000),
            (key("unknown", "unknown"), 1000),
            (key("worker", "worker"), 110),
        ]),
        "the enrolled standby with a work grant is a worker, enrollment alone holds nothing"
    );
    apply(
        "c-revoke",
        json!({"operation":"revoke","grant":"c-grant","reason":"The worker session ended"}),
    );
    bind(&apply, "first", 1, "a-copy");
    say(&log("pa"), "pa", 2)?;
    say(&log("pc"), "pc", 200)?;
    bind(&apply, "first", 2, "b");
    say(&log("pa"), "pa", 4)?;
    say(&log("pb"), "pb", 20)?;
    apply(
        "first-revoke",
        json!({"operation":"revoke_commission","commission":"first","reason":"Replace the holder."}),
    );
    say(&log("pb"), "pb", 40)?;
    let after = totals()?;
    assert_eq!(
        after,
        BTreeMap::from([
            (key("main", "main"), 1 + 2 + 20),
            (key("subagent", "main"), 10000),
            (key("unknown", "unknown"), 1000 + 200 + 4),
            (key("worker", "worker"), 10 + 100 + 40),
        ]),
        "a handoff between sessions of one provider keeps Main, later revocations never relabel earlier use"
    );
    assert_eq!(totals()?, after, "a repeated read classifies the same way");
    Ok(())
}

#[test]
fn nested_children_use_only_the_root_authority_even_on_a_locked_read() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let apply = journal(root);
    register(
        &apply,
        &[
            ("parent", "codex", "a"),
            ("middle", "codex", "z"),
            ("leaf", "codex", "b"),
        ],
    );
    let source = source(root);
    grant(&apply, &source, "middle");
    commission(&apply, &source, "main", &["leaf"]);
    bind(&apply, "main", 0, "leaf");
    let threads = codex(root, "('z','b'),('a','z')")?;
    let event = |input| {
        let stamp = stamp();
        json!({"timestamp":stamp,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":input,"cached_input_tokens":0,"cache_write_input_tokens":0,"output_tokens":0}}}})
    };
    for id in ["z", "b"] {
        let meta = json!({"type":"session_meta","payload":{"id":id}});
        rollout(&threads, root, id, &[meta, event(10)])?;
    }
    let read = |hours| summarize(root, hours);
    let initial = read(24)?;
    let groups = initial["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["role"], "subagent");
    assert_eq!(groups[0]["owner"], "unknown");
    assert_eq!(groups[0]["input"], 20);
    std::thread::sleep(std::time::Duration::from_millis(4));
    grant(&apply, &source, "parent");
    let mut log = fs::OpenOptions::new().append(true).open(root.join("b"))?;
    writeln!(log, "{}", event(17))?;
    let warm = read(24)?;
    let writer = ledger(root)?;
    let cursor = || {
        writer.query_row(
            "SELECT cursor FROM sources WHERE source=?",
            [storage::digest(b"codex\0b")],
            |r| r.get::<_, String>(0),
        )
    };
    let before = cursor()?;
    writer.execute_batch("BEGIN IMMEDIATE")?;
    writeln!(log, "{}", event(22))?;
    let saved = read(1)?;
    assert_eq!(
        saved["at"].as_u64().unwrap() - saved["since"].as_u64().unwrap(),
        3_600_000
    );
    assert_eq!(saved["refreshBlocked"], true);
    assert_eq!(saved["coverage"]["codex"], json!([3, 0, 3]));
    assert_eq!(saved["groups"], warm["groups"]);
    assert_eq!(cursor()?, before);
    // A late correction to the journal must reclassify even a saved reading.
    let db = storage::database(&root.join("journal.sqlite3"))?;
    db.execute(
        "UPDATE workspace_grants SET revoked_at=document->>'recorded_at' WHERE session='parent'",
        [],
    )?;
    assert_eq!(read(1)?["groups"][0]["input"], 27);
    db.execute(
        "UPDATE workspace_grants SET revoked_at=NULL WHERE session='parent'",
        [],
    )?;
    writer.execute_batch("ROLLBACK")?;
    let fresh = read(1)?;
    let groups = fresh["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|g| g["role"] == "subagent"));
    assert!(
        groups
            .iter()
            .any(|g| g["owner"] == "unknown" && g["input"] == 20)
    );
    assert!(
        groups
            .iter()
            .any(|g| g["owner"] == "worker" && g["input"] == 12)
    );
    assert_eq!(read(1)?["groups"], fresh["groups"]);
    threads.execute("INSERT INTO thread_spawn_edges VALUES ('other','z')", [])?;
    let conflict = read(1)?;
    let groups = conflict["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["role"], "subagent");
    assert_eq!(groups[0]["owner"], "unknown");
    assert_eq!(groups[0]["input"], 32);
    threads.execute(
        "DELETE FROM thread_spawn_edges WHERE parent_thread_id='other'",
        [],
    )?;
    threads.execute("INSERT INTO thread_spawn_edges VALUES ('b','a')", [])?;
    assert_eq!(read(1)?["groups"][0]["owner"], "unknown");
    threads.execute("DROP TABLE thread_spawn_edges", [])?;
    let incomplete = read(1)?;
    assert_eq!(incomplete["groups"][0]["role"], "unknown");
    assert_eq!(incomplete["coverage"]["codex"], json!([3, 1, 2]));
    Ok(())
}

#[test]
fn a_report_joins_the_tokens_devices_and_outcomes_of_its_period() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let now = now_ms();
    let apply = journal(root);
    register(&apply, &[("s1", "claude", "worker")]);
    grant(&apply, &source(root), "s1");
    let quota = json!({"positive":true,"updated_at":now - 2*3_600_000,"reset_at":now + 3_600_000});
    let local = json!({"host":"localbox","checked_at":now,"agents":{"codex":{"profile":"recognized","observer":true,"configured":true,"quota":quota}}});
    fs::write(
        root.join("worker-local.json"),
        json!([local, ["peerbox"]]).to_string(),
    )?;
    let peer = json!({"host":"peerbox","checked_at":now - 1000,"agents":{"claude":{"profile":"recognized","observer":true,"configured":true,
        "quota":{"positive":false,"updated_at":now - 1000,"reset_at":now + 3_600_000}}}});
    fs::write(
        root.join("worker-peers.json"),
        json!({"peerbox":peer}).to_string(),
    )?;
    let stamp = |at: u64| {
        time::OffsetDateTime::from_unix_timestamp((at / 1000) as i64)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    };
    let project = root.join(".claude/projects/test");
    fs::create_dir_all(&project)?;
    let log = json!({"timestamp":stamp(now - 5_000),"sessionId":"worker","requestId":"req","type":"assistant",
        "message":{"id":"msg","model":"demo","usage":{"input_tokens":4,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens":3}}});
    fs::write(project.join("worker.jsonl"), format!("{log}\n"))?;
    let task = json!({"id":"delivered","state":{"phase":"accepted"},"repository":"app","latest_report":"r",
        "revisions":[{"consumer":"buyer"}],"reports":[{"id":"r","commit":"7".repeat(40)}],
        "assessments":[{"consumer":"buyer","report":"r","recorded_at":stamp(now - 60_000),"verdict":"accept",
            "evidence":[{"reference":"reviewed files","observation":"Consumer observed the delivered result."}]}]});
    let journal = storage::database(&root.join("journal.sqlite3"))?;
    journal.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS landing_progress(task TEXT PRIMARY KEY, report TEXT NOT NULL, status TEXT NOT NULL, review_commit TEXT, review_receipt TEXT);
         CREATE TABLE IF NOT EXISTS workspace_report_gates(report TEXT PRIMARY KEY, status TEXT NOT NULL, observation TEXT NOT NULL, recorded_at TEXT NOT NULL);
         INSERT INTO missions VALUES('m','{{}}');
         INSERT INTO tasks VALUES('delivered','m','{task}');
         INSERT INTO landing_progress VALUES('delivered','r','done','{}','{{\"reference\":\"review\",\"observation\":\"ok\"}}');
         INSERT INTO workspace_report_gates VALUES('r','pass','ok','2026-12-19T00:00:01Z');",
        "8".repeat(40)
    ))?;
    for (hours, in_period) in [(24, true), (1, false)] {
        let report = summarize(root, hours)?;
        assert_eq!(report["tokens"], json!({"value":7,"complete":true}));
        let unknown = json!({"role":"unknown","value":7,"complete":true});
        assert_eq!(report["role_totals"][3], unknown);
        assert_eq!(report["outcomes"].as_array().unwrap().len(), 1);
        assert_eq!(report["outcomes"][0]["counted"], true);
        let devices = report["devices"].as_array().unwrap();
        let host = |name: &str| devices.iter().find(|d| d["host"] == name).unwrap();
        assert!(host("localbox").get("tokens").is_none());
        assert_eq!(host("localbox")["limits"][0]["in_period"], in_period);
        assert_eq!(host("peerbox")["tokens"], Value::Null);
        assert_eq!(host("peerbox")["limits"][0]["state"], "at_limit");
        assert!(!report.to_string().contains("worker.jsonl"));
    }
    Ok(())
}
