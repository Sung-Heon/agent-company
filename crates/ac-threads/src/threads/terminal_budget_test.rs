use super::*;
use serde_json::json;
use std::{collections::HashMap, time::Duration};

const SESSION: &str = "budget-session";
const MIB: u64 = 1024 * 1024;

fn row(n: usize, pad: usize) -> String {
    let text = format!("Word {n} {}", "x".repeat(pad));
    format!(
        "{}\n",
        json!({
            "parentUuid": "00000000-0000-4000-8000-0000000000aa", "isSidechain": false,
            "promptId": "00000000-0000-4000-8000-0000000000bb", "type": "user",
            "message": {"role": "user", "content": text}, "origin": {"kind": "human"},
            "turnOrigin": "human", "uuid": format!("u-{n}"),
            "timestamp": format!("2026-12-08T00:00:{:02}.000Z", n % 60),
            "userType": "external", "entrypoint": "cli", "cwd": "/work/project",
            "sessionId": SESSION, "version": "2.1.337", "gitBranch": "main"
        })
    )
}

fn none_recorded(
    _: &Path,
    _: &[String],
) -> ac_agents::Result<Option<HashMap<String, Option<String>>>> {
    Ok(Some(HashMap::new()))
}

fn watched(dir: &Path, log: &Path, session: &str) -> PathBuf {
    let hook = dir.join("inputs.sqlite3");
    let db = rusqlite::Connection::open(&hook).unwrap();
    db.execute_batch("CREATE TABLE IF NOT EXISTS input_event(id INTEGER PRIMARY KEY,session TEXT,turn TEXT,text TEXT,provider TEXT,checkout TEXT,source TEXT,at INTEGER);").unwrap();
    db.execute(
        "INSERT INTO input_event(session,turn,text,provider,source,at) VALUES (?1,'t','typed','claude',?2,1796688010)",
        rusqlite::params![session, log.to_str().unwrap()],
    )
    .unwrap();
    hook
}

#[test]
fn a_near_budget_log_that_imports_inline_reads_no_more_than_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("store");
    std::fs::create_dir_all(&root).unwrap();
    let log = dir.path().join("log.jsonl");
    let rows = |from: usize, to: usize| (from..to).map(|n| row(n, 20_000)).collect::<String>();
    std::fs::write(&log, rows(0, 30)).unwrap();
    crate::conversations::import("claude", &root, std::slice::from_ref(&log)).unwrap();
    let archived = std::fs::metadata(&log).unwrap().len();
    let mut text = std::fs::read_to_string(&log).unwrap();
    text.push_str(&rows(30, 45));
    std::fs::write(&log, text).unwrap();
    let length = std::fs::metadata(&log).unwrap().len();
    assert!(
        archived > MIB / 2 && length < MIB && length > MIB * 4 / 5,
        "{archived} {length}"
    );

    let hook = watched(dir.path(), &log, SESSION);
    let mut budget = Budget::with(MIB, Duration::from_secs(30));
    let (found, reach) =
        load_from((&root, none_recorded), &hook, &[SESSION], &mut budget).remove(0);
    assert!(found.is_some());
    assert_eq!(reach.log, Log::Matches, "{reach:?}");
    assert_eq!(reach.captured_later, Some(0), "{reach:?}");
    assert!(
        budget.read() <= MIB,
        "read {} bytes against a {MIB} byte budget",
        budget.read()
    );
    assert!(budget.read() >= length);
}

#[test]
fn sessions_read_together_share_one_budget() {
    for sessions in [["one", "other"], ["other", "one"]] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("store");
        std::fs::create_dir_all(&root).unwrap();
        for session in ["one", "other"] {
            let log = dir.path().join(format!("{session}.jsonl"));
            let rows = |to: usize| (0..to).map(|n| row(n, 20_000)).collect::<String>();
            std::fs::write(&log, rows(1).replace(SESSION, session)).unwrap();
            crate::conversations::import("claude", &root, std::slice::from_ref(&log)).unwrap();
            std::fs::write(&log, rows(30).replace(SESSION, session)).unwrap();
            watched(dir.path(), &log, session);
        }
        let hook = dir.path().join("inputs.sqlite3");
        let mut budget = Budget::with(MIB, Duration::from_secs(30));
        let read = load_from((&root, none_recorded), &hook, &sessions, &mut budget);
        let spoken = read.iter().map(|(found, _)| found.as_ref().unwrap());
        let spoken: Vec<_> = spoken.map(|found| found.statements.len()).collect();
        assert_eq!(spoken, [30, 1], "each log fits alone, both do not");
    }
}

#[test]
fn a_large_log_is_imported_again_only_once_a_person_spoke_or_an_answer_ended() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("store");
    std::fs::create_dir_all(&root).unwrap();
    let log = dir.path().join("log.jsonl");
    let mut text: String = (0..60).map(|n| row(n, 20_000)).collect();
    std::fs::write(&log, &text).unwrap();
    let hook = watched(dir.path(), &log, SESSION);
    let needed = |text: &str| {
        if std::fs::read_to_string(&log).unwrap() != text {
            std::fs::write(&log, text).unwrap();
        }
        let mut budget = Budget::default();
        let mut watch = refresh::Watch::new(&root, SESSION, &log, &mut budget);
        let head = archived_head(&root, SESSION, &log);
        let state = watch.log(head.as_ref(), &mut budget);
        let tail = TailRead {
            agent: "claude",
            store: (&root, none_recorded),
            session: SESSION,
            log: &log,
        };
        let none = HookInputs {
            count: Some(0),
            latest_at: None,
        };
        pending_for(&tail, head.as_ref(), &watch, state, none, &mut budget).1
    };
    assert!(needed(&text), "this process has not read the log yet");
    load_from(
        (&root, none_recorded),
        &hook,
        &[SESSION],
        &mut Budget::default(),
    );
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while needed(&text) {
        assert!(
            std::time::Instant::now() < until,
            "the first import did not end"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let imported = text.len();
    let said = |stop: &str| {
        let message = json!({"role": "assistant", "stop_reason": stop, "content": [{"type": "text", "text": "Working."}]});
        let row = json!({"type": "assistant", "isSidechain": false, "uuid": stop, "sessionId": SESSION, "timestamp": "2026-12-08T00:01:00.000Z", "message": message});
        format!("{row}\n")
    };
    text.push_str(&said("tool_use"));
    assert!(!needed(&text), "work alone reads nothing again");
    assert!(needed(&format!("{text}{}", said("end_turn"))));
    assert!(needed(&format!("{text}{}", row(61, 1))));
    assert!(needed(&text.replacen("Word 1 ", "Word 9 ", 1)[..imported]));
    assert!(
        needed(&text[..text.len() / 2]),
        "a shorter file is another one"
    );
}

fn importing_once(
    root: &Path,
    _: &[String],
) -> ac_agents::Result<Option<HashMap<String, Option<String>>>> {
    let log = root.with_file_name("log.jsonl");
    let ahead = root.with_file_name("ahead.jsonl");
    if ahead.exists() {
        std::fs::rename(&ahead, &log)?;
        crate::conversations::import("claude", root, std::slice::from_ref(&log))?;
    }
    Ok(Some(HashMap::new()))
}

#[test]
fn words_another_reader_imports_during_a_read_are_shown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("store");
    std::fs::create_dir_all(&root).unwrap();
    let log = dir.path().join("log.jsonl");
    std::fs::write(&log, row(15, 1)).unwrap();
    crate::conversations::import("claude", &root, std::slice::from_ref(&log)).unwrap();
    std::fs::write(dir.path().join("ahead.jsonl"), row(15, 1) + &row(20, 1)).unwrap();
    let hook = watched(dir.path(), &log, SESSION);
    let mut budget = Budget::default();
    let read = load_from((&root, importing_once), &hook, &[SESSION], &mut budget);
    let (found, reach) = &read[0];
    assert_eq!(reach.captured_later, Some(0), "{reach:?}");
    assert_eq!(found.as_ref().unwrap().statements.len(), 2);
}
