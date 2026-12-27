use super::*;

#[test]
fn silence_does_not_count_toward_the_time_a_condition_stays_unknown() {
    let w = Store::new();
    w.start(&["manage"]);
    let mut report = json!({"operation":"observe","valid_seconds":1,"unknown_seconds":4,"settle_seconds":0,"readings":[
        {"subject":"probe","level":"unknown","summary":""}]});
    w.apply("first", "worker-a", report.clone());
    // Force Outage.tla's Return before Tick. Only the returning transaction
    // can notice and announce the silence before overwriting the last reading.
    let shift =
        "UPDATE workspace_readings SET since=strftime('%Y-%m-%dT%H:%M:%fZ',since,'-7 seconds'),
        observed_at=strftime('%Y-%m-%dT%H:%M:%fZ',observed_at,'-7 seconds')
        WHERE valid_seconds=1 AND unknown_seconds=4 AND settle_seconds=0";
    assert_eq!(w.db.execute(shift, []).unwrap(), 1);
    report["valid_seconds"] = json!(30);
    let receipt = w.apply("back", "worker-a", report.clone());
    assert_eq!(receipt["result"]["readings"], 1);
    assert_eq!(receipt["result"]["occurrences"]["open"], json!([]));
    threads::duty::tick(w.root.path()).unwrap();
    let posted = "SELECT count(*) FROM workspace_comments WHERE actor='controller'";
    assert_eq!(w.number(posted), 1);
    let began = std::time::Instant::now();
    for round in 1.. {
        assert!(began.elapsed().as_secs() < 30, "the condition never begins");
        w.apply(&format!("steady-{round}"), "worker-a", report.clone());
        threads::duty::tick(w.root.path()).unwrap();
        if threads::duty::count(&w.db).unwrap().began != 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    let age = "SELECT CAST(ROUND((julianday(began_at)-julianday(resumed_at))*86400000) AS INTEGER) FROM workspace_occurrences JOIN workspace_readings USING(source,subject) WHERE kind='condition'";
    assert!(w.number(age) >= 4000);
    let mut conditions = threads::duty::all(&w.db).unwrap();
    threads::duty::attach(&w.db, &mut conditions).unwrap();
    let condition = serde_json::to_value(&conditions[0]).unwrap();
    assert_eq!(condition["occurrence"]["cause"], "unknown");
}
