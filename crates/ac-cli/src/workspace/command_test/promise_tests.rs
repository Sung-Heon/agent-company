use super::*;
use crate::fixture::git;

fn bound_promise<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["promises"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap()
}

#[test]
fn a_matching_outcome_event_closes_only_its_promise() {
    let w = Workspace::new();
    let main = start(&w);
    let (_, task) = create_work(&w, &main);
    w.apply("bind-b", "worker-b", binding(1, "worker-b"));
    w.apply("promise-match", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see the task accepted.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"task","outcome_reference":task,"outcome_phase":"accepted"}));
    w.apply("promise-other", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will wait for a comment.","deadline":"1900-12-20T00:00:00Z","outcome_kind":"comment","outcome_reference":"absent-comment"}));
    w.apply("promise-missing", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see the missing task.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"task","outcome_reference":"missing-task","outcome_phase":"accepted"}));
    w.apply("promise-junk", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see an unknown kind.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"job","outcome_reference":"anything"}));
    w.apply("promise-ready", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see the existing comment.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"comment","outcome_reference":"intent"}));
    let view = w.show();
    let notified = bound_promise(&view, "promise-other")["notified_at"].clone();
    assert_eq!(notified.as_str().unwrap().len(), 24);
    let bound = bound_promise(&view, "promise-match");
    assert_eq!(bound["checkable"], true);
    assert_eq!(bound["outcome_holds"], false);
    assert_eq!(bound_promise(&view, "promise-ready")["status"], "open");
    for id in ["promise-missing", "promise-junk"] {
        assert_eq!(bound_promise(&view, id)["status"], "open");
        assert_eq!(bound_promise(&view, id)["checkable"], false);
    }
    w.reject("resolve-missing", "worker-a", json!({"operation":"resolve_promise","thread":main,"promise":"promise-missing","evidence":"missing-task","reason":null}));
    // The matching event: the task reaches the bound phase. The accept
    // write observes it and closes only its promise, leaving the record id
    // as evidence on the closed promise.
    let expected = thread(&w, &task)["basis"]["task"]["expected"].clone();
    let pickup = w.apply(
        "task-take",
        "worker-b",
        json!({"operation":"take","task":task,"expected":expected}),
    );
    let expected = thread(&w, &task)["basis"]["task"]["expected"].clone();
    w.apply("task-report", "worker-b", json!({"operation":"report","task":task,"expected":expected,"sortie":pickup["result"]["key"],"summary":"Fixture verification passed.","evidence":[{"reference":"fixture","observation":"Inspected the result."}]}));
    w.apply("task-accept", "worker-b", json!({"operation":"assess","task":task,"expected":thread(&w, &task)["basis"]["task"]["expected"],"report":"ws-task-report","verdict":"accept","summary":"The named technical consumer observed the result.","evidence":[{"reference":"fixture","observation":"Counterexample: Misattributed text.\nRuled out by comparing original bytes and actor."}]}));
    let view = w.show();
    let bound = bound_promise(&view, "promise-match");
    let other = bound_promise(&view, "promise-other");
    assert_eq!(bound["status"], "fulfilled");
    assert_eq!(bound["evidence"], task);
    // The close leaves a resolution comment naming the record.
    assert_eq!(bound["resolution"], "auto-close-promise-match");
    // The other promise bound elsewhere stays open and uncheckable.
    assert_eq!(other["status"], "open");
    assert_eq!(other["checkable"], false);
    w.reject("rebind-stranger", "worker-b", json!({"operation":"rebind_promise","thread":main,"promise":"promise-other","outcome_kind":"comment","outcome_reference":"intent","outcome_phase":null}));
    w.apply("rebind-other", "worker-a", json!({"operation":"rebind_promise","thread":main,"promise":"promise-other","outcome_kind":"comment","outcome_reference":"intent","outcome_phase":null}));
    let view = w.show();
    let other = bound_promise(&view, "promise-other");
    assert_eq!(other["status"], "open");
    assert_eq!(
        (&other["overdue"], &other["alert"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(other["notified_at"], notified);
    assert_eq!(other["outcome_holds"], true);
    w.apply("resolve-other", "worker-a", json!({"operation":"resolve_promise","thread":main,"promise":"promise-other","evidence":"intent","reason":null}));
    let view = w.show();
    let other = bound_promise(&view, "promise-other");
    assert_eq!(other["status"], "fulfilled");
    assert_eq!(other["evidence"], "intent");
    w.reject("rebind-closed", "worker-a", json!({"operation":"rebind_promise","thread":main,"promise":"promise-other","outcome_kind":"comment","outcome_reference":"intent","outcome_phase":null}));
    assert_eq!(bound_promise(&view, "promise-ready")["status"], "fulfilled");
    // An already closed promise cannot be resolved again.
    w.reject("resolve-after-close", "worker-a", json!({"operation":"resolve_promise","thread":main,"promise":"promise-match","evidence":task,"reason":null}));
}

#[test]
fn the_live_main_closes_a_promise_a_former_main_made_as_main() {
    let w = Workspace::new();
    let main = start(&w);
    let promise = json!({"operation":"promise","thread":main,"source":"intent","body":"I will verify it.","deadline":"2099-12-20T00:00:00Z"});
    w.apply("worker-vow", "worker-b", promise.clone());
    for id in ["kept", "dropped"] {
        w.apply(id, "worker-a", promise.clone());
    }
    let close = |id: &str| json!({"operation":"resolve_promise","thread":main,"promise":id,"evidence":null,"reason":"Decided not to do it."});
    w.reject("not-main-yet", "worker-b", close("kept"));
    w.apply("bind-b", "worker-b", binding(1, "worker-b"));
    w.reject("commander-closes", "commander", close("kept"));
    w.apply("after-tenure", "worker-a", promise.clone());
    w.reject("made-outside-tenure", "worker-b", close("after-tenure"));
    w.reject("rebind-inherited", "worker-b", json!({"operation":"rebind_promise","thread":main,"promise":"kept","outcome_kind":"comment","outcome_reference":"intent","outcome_phase":null}));
    w.apply("close-kept", "worker-b", json!({"operation":"resolve_promise","thread":main,"promise":"kept","evidence":"0123456789abcdef0123456789abcdef01234567","reason":null}));
    w.apply("close-dropped", "worker-b", close("dropped"));
    let view = w.show();
    assert_eq!(bound_promise(&view, "kept")["status"], "fulfilled");
    assert_eq!(bound_promise(&view, "dropped")["status"], "withdrawn");
    let closer = view["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "close-kept")
        .unwrap();
    assert_eq!(closer["actor"], "worker-b");
    w.apply("own-still", "worker-a", close("after-tenure"));
    w.reject("other-worker", "worker-a", close("worker-vow"));
}

fn commit_checkout(w: &Workspace) -> (std::path::PathBuf, String) {
    let repo = w.directory.path().join("checkout");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    std::fs::write(repo.join("base.txt"), "base\n").unwrap();
    git(&repo, &["add", "base.txt"]);
    git(&repo, &["commit", "-m", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "-b", "feature"]);
    std::fs::write(repo.join("feature.txt"), "feature\n").unwrap();
    git(&repo, &["add", "feature.txt"]);
    git(&repo, &["commit", "-m", "feature"]);
    let feature = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["update-ref", "refs/remotes/origin/main", &base]);
    (repo, feature)
}

#[test]
fn a_commit_not_on_main_stays_open_then_closes_on_main() {
    let w = Workspace::new();
    let main = start(&w);
    let (repo, feature) = commit_checkout(&w);
    // The promise's conversation is about main, so its repository is ac,
    // whose checkout this test maps to the fixture repository.
    std::fs::write(
        w.directory.path().join("repositories.json"),
        json!({"ac": repo}).to_string(),
    )
    .unwrap();
    w.apply("promise-commit", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see the commit on main.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"commit","outcome_reference":feature}));
    let view = w.show();
    let bound = bound_promise(&view, "promise-commit");
    assert_eq!(bound["status"], "open");
    assert_eq!(bound["checkable"], true);
    assert_eq!(bound["outcome_holds"], false);
    // A later write must not silently close it: the commit is known to the
    // checkout but is not an ancestor of origin/main yet.
    w.apply(
        "later-note",
        "commander",
        json!({"operation":"comment","thread":main,"body":"A later note."}),
    );
    let view = w.show();
    let bound = bound_promise(&view, "promise-commit");
    assert_eq!(bound["status"], "open");
    assert_eq!(bound["outcome_holds"], false);
    // Once the commit enters main, the next write closes only its promise.
    git(&repo, &["update-ref", "refs/remotes/origin/main", &feature]);
    w.apply(
        "merged-note",
        "commander",
        json!({"operation":"comment","thread":main,"body":"Merged."}),
    );
    let view = w.show();
    let bound = bound_promise(&view, "promise-commit");
    assert_eq!(bound["status"], "fulfilled");
    assert_eq!(bound["evidence"], feature);
    assert_eq!(bound["resolution"], "auto-close-promise-commit");
    std::fs::write(
        w.directory.path().join("repositories.json"),
        json!({"ac": w.directory.path().join("absent")}).to_string(),
    )
    .unwrap();
    w.apply("promise-missing", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see a commit with no checkout.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"commit","outcome_reference":feature}));
    let view = w.show();
    let missing = bound_promise(&view, "promise-missing");
    assert_eq!(missing["status"], "open");
    assert_eq!(missing["checkable"], false);
    std::fs::write(
        w.directory.path().join("repositories.json"),
        json!({"ac": repo}).to_string(),
    )
    .unwrap();
    w.apply("promise-unknown", "worker-a", json!({"operation":"promise","thread":main,"source":"intent","body":"I will see an unknown commit.","deadline":"2099-12-20T00:00:00Z","outcome_kind":"commit","outcome_reference":"0123456789abcdef0123456789abcdef01234567"}));
    let view = w.show();
    let unknown = bound_promise(&view, "promise-unknown");
    assert_eq!(unknown["status"], "open");
    assert_eq!(unknown["checkable"], false);
}
