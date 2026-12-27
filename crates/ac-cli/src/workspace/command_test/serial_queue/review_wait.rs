use super::arrival::deliver;
use super::*;

fn arrival_passed(w: &Workspace, name: &str, base: &str) {
    let report = format!("ws-{name}-report");
    wait(w.directory.path(), "arrival review off the lane", || {
        fs::read_dir(&w.store).unwrap().any(|entry| {
            let path = entry.unwrap().path();
            path.extension().is_some_and(|kind| kind == "json")
                && fs::read(path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                    .is_some_and(|row| {
                        row["report"] == report
                            && row["base"] == base
                            && row["verdict"] == "pass"
                            && row["model"].as_str().is_some_and(|model| !model.is_empty())
                    })
        })
    });
}

fn reviewed_off_lane(w: &mut Workspace) {
    let root = w.directory.path().canonicalize().unwrap();
    let repo = root.join("builtin-checkout");
    let posts = fs::read(root.join("created")).unwrap();
    w.stop();
    fs::remove_file(root.join("arrival-fixture")).unwrap();
    w.start();
    deliver(w, &repo, "blocked", "main", &["reject-arrival", "caller"]);
    deliver(w, &repo, "clash", "main^", &["clash"]);
    deliver(w, &repo, "clean", "main", &["clean"]);
    let db = rusqlite::Connection::open(w.store.join("journal.sqlite3")).unwrap();
    let exists = |sql: String| db.prepare(&sql).unwrap().exists([]).unwrap();
    for (name, cause) in [
        ("blocked", "retry loses the marker"),
        ("clash", "conflicts with main"),
    ] {
        wait(&root, "repair off the lane", || {
            exists(format!(
                "SELECT 1 FROM landing_progress WHERE report='ws-{name}-report' AND status='retry'"
            )) && exists(format!(
                "SELECT 1 FROM workspace_comments WHERE thread='ws-{name}-task' AND id GLOB 'repair-*' AND instr(body,'{cause}')"
            ))
        });
    }
    arrival_passed(w, "clean", &git(&repo, &["rev-parse", "main"]));
    assert_eq!(fs::read(root.join("created")).unwrap(), posts);
}

fn updated(root: &std::path::Path, prior: &Value) -> Value {
    use sha2::{Digest, Sha256};
    let items: Vec<Value> =
        serde_json::from_slice(&fs::read(root.join("comments")).unwrap()).unwrap();
    let records: Vec<Value> = items
        .iter()
        .map(|c| json!([c["id"], c["user"]["login"], c["updated_at"], c["body"]]))
        .collect();
    let digest: String = Sha256::digest(serde_json::to_vec(&records).unwrap())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut fresh = prior.clone();
    let text = prior["observation"].as_str().unwrap();
    let (read, _) = text.split_once("discussion SHA256 ").unwrap();
    fresh["observation"] = json!(format!("{read}discussion SHA256 {digest}"));
    assert_ne!(fresh, *prior);
    fresh
}

fn scans(root: &std::path::Path, db: &rusqlite::Connection) {
    for _ in 0..2 {
        db.execute(
            "INSERT INTO landing_progress(task,report,status) VALUES('obsolete','old','active')",
            [],
        )
        .unwrap();
        wait(root, "queue scan", || {
            !db.prepare("SELECT 1 FROM landing_progress WHERE task='obsolete'")
                .unwrap()
                .exists([])
                .unwrap()
        });
    }
}

fn one_lane(queued: bool) -> (Queue, Vec<String>, Lane, String) {
    let (mut q, commits) = Queue::single(&["manual", "first"], "");
    let first = q.publish("first", &commits[0], 7);
    q.in_ci(&first);
    let third = if queued {
        let commit = deliver(&mut q.w, &q.repo, "third", "main", &["third"]);
        arrival_passed(&q.w, "third", &q.base);
        commit
    } else {
        String::new()
    };
    assert_eq!(q.posts().len(), 1);
    (q, commits, first, third)
}

#[test]
fn a_decision_on_a_newer_reply_wakes_the_parked_review() {
    let (mut q, _, first, _) = one_lane(false);
    q.verify(&first);
    let prior = helpers::review(&q.w, &first.task(), &first.head, None);
    q.wait("parked review", || q.parked(&first));
    q.w.stop();
    q.reply(&first, "New evidence");
    q.w.start();
    let fresh = updated(&q.root, &prior);
    helpers::judge(&q.w, &first.task(), &first.report(), "fresh", &fresh);
    q.wait("merge after the newer decision", || q.sent().is_some());
    assert_eq!(q.sent().unwrap(), first.head);
}

#[test]
fn main_moving_past_a_confirmed_publication_frees_the_lane_after_restart() {
    let (mut q, commits, first, third) = one_lane(true);
    q.wait("confirmed publication", || {
        q.exists("SELECT 1 FROM landing_publication_bindings WHERE report='ws-first-report' AND confirmed=1")
    });
    q.judge(&first, "pass");
    q.w.stop();
    let git = |args: &[&str]| git(&q.repo, args);
    git(&["switch", "-qc", "upstream", "main"]);
    fs::write(q.repo.join("upstream"), "upstream").unwrap();
    git(&["add", "upstream"]);
    git(&["commit", "-qm", "upstream"]);
    let moved = git(&["rev-parse", "HEAD"]);
    git(&["push", "-q", "origin", "HEAD:main"]);
    git(&["switch", "-q", "main"]);
    q.green(&moved);
    let mut foreign = first.clone();
    foreign.number = 99;
    foreign.pr["head"]["ref"] = json!("another");
    q.ci(&foreign, "in_progress", Value::Null);
    q.w.start();
    q.logged(&format!("waits for the Verify run of {}", first.head));
    arrival_passed(&q.w, "third", &moved);
    assert_eq!(q.posts().len(), 1);
    assert!(q.lines("cancelled").is_empty());
    q.w.stop();
    q.verify(&first);
    q.w.start();
    q.base.clone_from(&moved);
    let next = q.publish("third", &third, 8);
    q.untouched();
    q.restart();
    q.in_ci(&next);
    q.verify(&next);
    q.judge(&next, "blocker");
    q.repairing(&next);
    assert!(q.lines("cancelled").is_empty());
    let again = q.publish("first", &commits[0], 7);
    assert!(q.exists(&format!(
        "SELECT 1 FROM landing_publication_bindings WHERE report='ws-first-report' AND base='{moved}' AND head='{}'",
        again.head
    )));
    q.untouched();
    assert_eq!(q.posts().len(), 3);
    assert_eq!(q.lines("builtin-bin/pushes").len(), 3);
}

#[test]
fn review_wait_survives_restart_and_sends_next_report_to_repair() {
    let (mut q, _, first, third) = one_lane(true);
    q.verify(&first);
    let prior = helpers::review(&q.w, &first.task(), &first.head, None);
    let other = q.publish("third", &third, 8);
    assert!(q.parked(&first));
    q.untouched();
    q.restart();
    q.in_ci(&other);
    q.verify(&other);
    q.judge(&other, "blocker");
    q.repairing(&other);
    q.w.stop();
    q.expose(&first, &json!([first.ready()]));
    q.reply(&first, "New evidence");
    q.verify(&first);
    let branch = first.pr["head"]["ref"].as_str().unwrap();
    fs::remove_file(q.root.join(branch)).unwrap();
    fs::write(q.root.join("missing-pr"), "").unwrap();
    q.w.start();
    helpers::judge(&q.w, &first.task(), &first.report(), "old", &prior);
    fs::write(q.root.join("fail-read"), "pulls?").unwrap();
    q.wait("fresh lookup", || q.root.join("read-failed").exists());
    fs::remove_file(q.root.join("read-failed")).unwrap();
    q.wait("missing lookup result", || {
        q.lines("missing-pr").iter().any(|line| line == branch)
    });
    q.untouched();
    assert_eq!(q.posts().len(), 2);
    q.save(branch, &first.pr);
    let fresh = helpers::review(&q.w, &first.task(), &first.head, Some(&prior));
    q.wait("parked after the old pass", || q.parked(&first));
    q.w.restart_with("count-polls", "");
    let db = rusqlite::Connection::open(q.w.store.join("journal.sqlite3")).unwrap();
    scans(&q.root, &db);
    assert!(!q.root.join("polls").exists());
    q.untouched();
    helpers::judge(&q.w, &first.task(), &first.report(), "fresh", &fresh);
    q.wait("authorized merge", || q.sent().is_some());
    assert_eq!(q.sent().unwrap(), first.head);
    assert!(q.repo.join(".git/ac-landing-pending").exists());
    let fenced = "SELECT 1 FROM landing_install_fence WHERE report='ws-first-report'";
    assert!(q.exists(fenced));
    assert_eq!(q.posts().len(), 2);
    assert_eq!(q.lines("builtin-bin/pushes").len(), 2);
    reviewed_off_lane(&mut q.w);
    assert!(q.exists(fenced));
}
