use super::*;
use crate::test_child::{in_a_child, repository};
use crate::worker::generated::Progress;
use std::{
    path::Path,
    time::{Duration, SystemTime},
};

const MIN: u64 = 60_000;
const SHELL: u64 = 2_000_000_000;
const DOWN: &str = "http://127.0.0.1:1";

fn overlord(turn: u64) -> String {
    let body = serde_json::json!({"sessions":[{
        "pane":"%1","state":"working","state_approx":false,"pending_questions":0,
        "session_id":null,"latest_request":null,"agent":"claude",
        "pid":SHELL,"started":7,"task":{"started_at":turn}
    }]});
    crate::test_http::serve(vec![(200, body.to_string())]).0
}

fn read(base: &str, at: u64) -> (Member, Progress) {
    let row = members(base, at).unwrap().remove(0);
    let prev = if row.candidate {
        Progress::Candidate
    } else {
        Progress::Running
    };
    let class =
        crate::worker::generated::progress(row.readable, row.advanced_at, row.sampled_at, prev);
    (row, class)
}

#[test]
fn an_overlord_outage_leaves_a_pane_member_unknown_until_the_next_reading() {
    in_a_child(|root| {
        repository(root);
        let claim = crate::slots::claim(&root.join("repo"), "w1", "HEAD").unwrap();
        let files = Path::new(claim["tree"].as_str().unwrap()).join(".worker");
        std::fs::create_dir_all(&files).unwrap();
        let record = files.join("worker.json");
        std::fs::write(
            &record,
            serde_json::json!({"agent":"claude","task":"t","pane":"%1","pid":SHELL,"started":7})
                .to_string(),
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&record)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(30 * 60))
            .unwrap();
        let now = millis(SystemTime::now()).unwrap();

        let mut unread = Vec::new();
        for minute in [0, 2] {
            let (row, class) = read(DOWN, now + minute * MIN);
            assert_eq!(class, Progress::Unknown, "minute {minute}");
            assert!(!row.candidate && !row.readable, "minute {minute}");
            assert_eq!(row.name.as_deref(), Some("w1"));
            unread.push((row.sampled_at, row.advanced_at));
        }
        assert_eq!(unread, [(0, 0), (0, 0)], "an outage records no sample");
        let first = now - MIN;
        read(&overlord(first), now + 4 * MIN);
        let (row, class) = read(&overlord(first), now + 6 * MIN);
        if !cfg!(target_os = "linux") {
            assert_eq!(class, Progress::Unknown);
            assert!(!row.readable && !row.candidate);
            return;
        }
        assert_eq!(
            (class, row.candidate, row.advanced_at),
            (Progress::Running, false, first),
            "the turn dates the member, not the older worker record"
        );

        let (lost, class) = read(DOWN, now + 30 * MIN);
        assert_eq!(class, Progress::Unknown);
        assert_eq!(
            (lost.sampled_at, lost.advanced_at, lost.candidate),
            (row.sampled_at, row.advanced_at, false),
            "an outage keeps the last real reading"
        );
        let (row, class) = read(&overlord(now + 31 * MIN), now + 32 * MIN);
        assert_eq!(
            (class, row.kinds, row.advanced_at),
            (Progress::Recovered, vec![Kind::Turn], now + 32 * MIN)
        );

        let (row, class) = read(&overlord(now + 31 * MIN), now + 60 * MIN);
        assert_eq!(
            (class, row.candidate),
            (Progress::Candidate, true),
            "a listed pane whose turn stood still is still a stall candidate"
        );

        let (token, tree) = (claim["token"].as_str().unwrap(), files.parent().unwrap());
        let taken = Some("s1".to_owned());
        let claim = pane_claim(token, tree, &files, &Value::Null, None, taken.clone());
        observe(&claim, None, now + 70 * MIN).unwrap();
        let (row, _) = read(&overlord(now + 71 * MIN), now + 72 * MIN);
        assert_eq!(row.sortie, taken, "the worker pass recorded the take");
    });
}
