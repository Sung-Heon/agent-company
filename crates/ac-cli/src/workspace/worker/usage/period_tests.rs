use super::*;
use crate::workspace::worker::machines::limits;
use serde_json::json;
use std::fs;

#[test]
fn token_totals_keep_unknown_and_zero_apart() {
    let group = |noncached: Value, partial: bool| {
        vec![
            json!({"role":"main","owner":"main","noncached":noncached,"output":3,"partial":partial}),
        ]
    };
    let full = || group(json!(4), false);
    let read = |missing: u8, partial: u8| json!({"claude":[1,missing,partial]});
    for (groups, coverage, blocked, main, unused) in [
        (full(), read(0, 0), false, (Some(7), true), (Some(0), true)),
        (full(), read(0, 0), true, (Some(7), false), (None, false)),
        (full(), read(1, 0), false, (Some(7), false), (None, false)),
        (full(), read(0, 1), false, (Some(7), false), (None, false)),
        (
            group(json!(4), true),
            read(0, 0),
            false,
            (Some(7), false),
            (Some(0), true),
        ),
        (
            group(Value::Null, false),
            read(0, 0),
            false,
            (Some(3), false),
            (Some(0), true),
        ),
        (vec![], read(0, 0), false, (Some(0), true), (Some(0), true)),
        (vec![], json!({}), false, (None, false), (None, false)),
    ] {
        let (total, roles) = totals::summarize(&groups, &coverage, blocked);
        let said =
            |(value, complete): (Option<u64>, bool)| json!({"value":value,"complete":complete});
        assert_eq!(total, said(main), "{groups:?} {coverage} {blocked}");
        let named = ["main", "worker", "subagent", "unknown"];
        for (role, (name, (value, complete))) in roles
            .iter()
            .zip(named.into_iter().zip([main, unused, unused, unused]))
        {
            assert_eq!(
                *role,
                json!({"role":name,"value":value,"complete":complete})
            );
        }
    }
}

#[test]
fn devices_union_local_peers_and_imported_surveys_without_zero_fill() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let now = machines::now();
    let survey = |host: &str, checked_at: u64, quota: Value| json!({"host":host,"checked_at":checked_at,"agents":{"codex":{"profile":"recognized","observer":true,"configured":true,"quota":quota}}});
    let local = survey(
        "localbox",
        now,
        json!({"positive":true,"updated_at":now - 2*3_600_000,"reset_at":now + 3_600_000}),
    );
    fs::write(
        root.join("worker-local.json"),
        json!([local, ["peerbox", "unseenbox"]]).to_string(),
    )?;
    let peer = survey(
        "peerbox",
        now - 1000,
        json!({"positive":false,"updated_at":now - 1000,"reset_at":now + 3_600_000}),
    );
    let imported = survey(
        "importedbox",
        now - 1000,
        json!({"positive":true,"updated_at":now - 1000,"reset_at":now + 3_600_000}),
    );
    let old = survey(
        "oldbox",
        now - 1_200_001,
        json!({"positive":true,"updated_at":now - 1_199_999,"reset_at":now + 3_600_000}),
    );
    let unsupported = json!({"host":"newbox","checked_at":now,"agents":{},"future":"unknown"});
    fs::write(
        root.join("worker-peers.json"),
        json!({"peerbox":peer,"importedbox":imported,"oldbox":old,"newbox":unsupported,"localbox":local}).to_string(),
    )?;
    let rows = limits::hosts(root, now - 3_600_000, now);
    let host = |name: &str| rows.iter().find(|r| r["host"] == name).unwrap();
    assert_eq!(rows.len(), 6, "the local machine is never also a peer");
    assert_eq!(rows.iter().filter(|r| r["local"] == true).count(), 1);
    assert_eq!(host("oldbox")["fresh"], false);
    assert_eq!(host("oldbox")["limits"][0]["state"], "expired");
    assert_eq!(host("newbox")["checked_at"], serde_json::Value::Null);
    assert_eq!(host("localbox")["limits"][0]["state"], "expired");
    assert_eq!(host("localbox")["limits"][0]["in_period"], false);
    assert_eq!(host("peerbox")["limits"][0]["state"], "at_limit");
    assert!(host("peerbox")["limits"][0].get("positive").is_none());
    assert_eq!(host("peerbox")["limits"][0]["in_period"], true);
    assert_eq!(host("importedbox")["limits"][0]["state"], "available");
    assert_eq!(host("unseenbox")["checked_at"], serde_json::Value::Null);
    assert_eq!(host("unseenbox")["limits"], json!([]));
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("worker-peers.json"),
        json!({"importedbox":survey("importedbox", now, json!(null))}).to_string(),
    )?;
    let rows = limits::hosts(dir.path(), now - 3_600_000, now);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["local"], true);
    assert!(rows[0]["host"].is_null());
    assert_eq!(rows[1]["host"], "importedbox");
    assert_eq!(rows[1]["limits"][0]["state"], "unknown");
    Ok(())
}
