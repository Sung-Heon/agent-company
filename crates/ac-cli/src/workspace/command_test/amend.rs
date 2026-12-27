use super::*;

use crate::fixture::amend;

fn started_with_key() -> (Workspace, Overlord, String) {
    let started = started(vec![]);
    started.0.issue_key("worker-a");
    started
}

#[test]
fn an_amended_message_keeps_its_original_and_reaches_a_receiver_that_held_it_once_as_a_correction()
{
    let own = || pane("%1", "codex", OWN, "idle", json!({}));
    let (w, stand, thread) = started_with_key();
    let before = w.show();
    let original = before["comments"][0].clone();
    w.reject("theirs", "worker-a", amend(&thread, "request", "Not mine"));
    w.reject(
        "same",
        "commander",
        amend(&thread, "request", original["body"].as_str().unwrap()),
    );
    w.reject(
        "elsewhere",
        "commander",
        amend("no-thread", "request", "Lost"),
    );

    w.apply(
        "fix-1",
        "commander",
        amend(&thread, "request", "Fixed first"),
    );
    let view = w.show();
    let message = &view["comments"][0];
    assert_eq!(message["body"], "Fixed first");
    assert_eq!(message["amended"]["original"], original["body"]);
    assert_eq!(message["amended"]["id"], "fix-1");
    assert_eq!(
        message["source"], original["source"],
        "the original stays the source"
    );
    assert_eq!(view["comments"].as_array().unwrap().len(), 1);
    let coverage = |view: &Value| view["threads"][0]["coverage"].clone();
    assert_eq!(coverage(&view)["count"], coverage(&before)["count"]);
    assert_ne!(
        coverage(&view)["digest"],
        coverage(&before)["digest"],
        "an amendment is new input"
    );
    assert_eq!(view["delivery"]["pending"][0]["count"], 1);

    stand.set(vec![own()]);
    let first = stand.post(200, 0);
    let text = first["text"].as_str().unwrap();
    assert!(
        text.contains(", message request:\n> Fixed first\n"),
        "{text}"
    );
    let view = w.show();
    assert!(view["delivery"]["attempts"][0]["messages"][0]["corrects"].is_null());
    assert_eq!(
        view["delivery"]["attempts"][0]["messages"][0]["digest"],
        view["comments"][0]["amended"]["digest"]
    );
    assert_eq!(view["comments"][0]["acknowledged_by"], json!(["worker-a"]));

    w.apply(
        "fix-2",
        "commander",
        amend(&thread, "request", "Fixed twice"),
    );
    let read = |digest: &Value| json!({"operation":"acknowledge","thread":thread,"comment":"request","digest":digest});
    w.reject("read-nothing", "worker-a", read(&json!("0".repeat(64))));
    let first_text = &view["comments"][0]["amended"]["digest"];
    w.apply("read-first", "worker-a", read(first_text));
    let view = w.show();
    assert_eq!(
        view["comments"][0]["acknowledged_by"],
        json!([]),
        "reading an earlier text is not reading the latest"
    );
    assert_eq!(view["delivery"]["pending"][0]["count"], 1);
    stand.answers(Some((409, crate::overlord::refusal::INPUT_NOT_CLEAR)));
    sql(&w, EXPIRE);
    stand.post(409, 0);
    stand.answers(None);
    let second = stand.post(200, 1);
    let updated = &view["comments"][0];
    assert_eq!(updated["body"], "Fixed twice");
    assert_eq!(updated["amended"]["original"], original["body"]);
    let at = updated["amended"]["at"].as_str().unwrap();
    let text = second["text"].as_str().unwrap();
    let head = format!(
        ", message request, corrected by its author at {at} and replacing the text you were given:\n> Fixed twice\n"
    );
    assert!(text.contains(&head), "{text}");
    let view = w.show();
    let attempts = view["delivery"]["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 2, "a refused correction leaves no attempt");
    assert_eq!(attempts[1]["messages"][0]["corrects"], 1);
    assert_eq!(view["comments"][0]["acknowledged_by"], json!(["worker-a"]));
    assert_eq!(view["delivery"]["pending"], json!([]));

    sql(&w, EXPIRE);

    say(&w, "worker-a", &thread, "mine");
    w.reject(
        "not-yours",
        "commander",
        amend(&thread, "mine", "Yours now"),
    );
    w.apply("fix-own", "worker-a", amend(&thread, "mine", "Mine, fixed"));
    let view = w.show();
    assert_eq!(view["comments"][0]["body"], "Fixed twice");
    assert_eq!(view["comments"][1]["body"], "Mine, fixed");
    stand.rounds();
    assert_eq!(
        stand.posts(200).len(),
        2,
        "an author is not sent its own correction"
    );
}

#[test]
fn a_refused_attempt_never_takes_back_the_text_its_receiver_acknowledged_by_hand_meanwhile() {
    let own = || pane("%1", "codex", OWN, "idle", json!({}));
    let (w, stand, thread) = started_with_key();
    let original = w.show()["comments"][0]["source"]["snapshot"].clone();
    w.apply("fix", "commander", amend(&thread, "request", "Fixed"));
    stand.holds(true);
    stand.answers(Some((409, crate::overlord::refusal::INPUT_NOT_CLEAR)));
    stand.set(vec![own()]);
    stand.asked();
    let latest = w.show()["comments"][0]["amended"]["digest"].clone();
    let read = |digest: &Value| json!({"operation":"acknowledge","thread":thread,"comment":"request","digest":digest});
    w.apply("read-latest", "worker-a", read(&latest));
    w.apply("read-original", "worker-a", read(&original));
    stand.holds(false);
    stand.post(409, 0);
    until("the refused attempt to be taken back", || {
        let attempts = w.show()["delivery"]["attempts"].clone();
        attempts.as_array().unwrap().is_empty().then_some(())
    });
    let view = w.show();
    assert_eq!(
        view["comments"][0]["acknowledged_by"],
        json!(["worker-a"]),
        "the refusal leaves the latest text acknowledged by hand held"
    );
    assert_eq!(view["delivery"]["pending"], json!([]));
    stand.answers(None);
    say(&w, "commander", &thread, "next");
    let typed = stand.post(200, 0);
    let text = typed["text"].as_str().unwrap();
    assert!(text.contains("> next") && !text.contains("> Fixed"), "{text}");
}

#[test]
fn reports_only_after_reading_each_required_task_message() {
    for engine in ["codex", "opencode"] {
        check_report_reads(engine);
    }
}

fn check_report_reads(engine: &str) {
    let (mut w, stand, task) = begun(engine, vec![]);
    bind_main(&w);
    let first = w.show()["comments"][0].clone();
    w.apply("work","commander",json!({"operation":"grant","session":"worker-a","scope":{"kind":"company"},"capabilities":["work"],"source":first["source"],"reason":"Read corrections"}));
    w.apply("instruction","worker-c",json!({"operation":"comment","thread":task,"body":"Use blue"}));
    let old = w.show()["comments"][1].clone();
    w.apply(
        "take",
        "worker-a",
        json!({"operation":"take","task":task,"expected":w.basis()}),
    );
    let report = json!({"operation":"report","task":task,"expected":w.basis(),"sortie":"ws-take","summary":"Done.","evidence":[{"reference":"fixture","observation":"Read."}]});
    let read = |row: &Value| json!({"operation":"acknowledge","thread":row["thread"],"comment":row["id"],"digest":row["amended"].get("digest").unwrap_or(&row["source"]["snapshot"])});
    // Main edits an older instruction, then leaves the role before delivery.
    w.apply("change", "worker-c", amend(&task, "instruction", "Use green"));
    w.apply("rotate","commander",json!({"operation":"revoke_commission","commission":"main-duty","reason":"Rotate main"}));
    stand.set(vec![pane("%1", engine, OWN, "idle", json!({}))]);
    stand.post(200, 0);
    assert_eq!(w.show()["delivery"]["pending"], json!([]));
    stand.set(vec![]);
    w.apply("read-old", "worker-a", read(&old));
    w.stop();
    w.start();
    let refused = w.command("done", "worker-a", report.clone()).output().unwrap();
    assert_eq!(refused.status.code(), Some(2));
    let reason = String::from_utf8_lossy(&refused.stderr);
    assert!(reason.contains("instruction on ") && reason.contains("amended.digest"), "{reason}");
    assert_eq!(reason.contains("request on "), engine == "opencode", "{reason}");
    if engine == "opencode" {
        w.apply("read-first", "worker-a", read(&first));
    }
    let latest = w.show()["comments"][1].clone();
    assert_eq!(latest["body"], "Use green");
    w.apply("read-new", "worker-a", read(&latest));
    // A second task conversation arrives after the last read.
    w.apply("side","commander",json!({"operation":"discuss","target":{"kind":"task","id":task},"session":"worker-a","body":"Include the date"}));
    w.reject("done", "worker-a", report.clone());
    let side = w.show()["comments"][2].clone();
    assert_eq!(side["body"], "Include the date");
    w.apply("read-side", "worker-a", read(&side));
    w.apply("read-side", "worker-a", read(&side));
    assert_eq!(w.show()["delivery"]["pending"], json!([]));
    w.apply("done", "worker-a", report);
}
