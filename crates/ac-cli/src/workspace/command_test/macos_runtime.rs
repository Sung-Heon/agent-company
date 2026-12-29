use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

#[test]
fn macos_reply_routing_shares_private_home_runtime_dir_without_xdg_runtime_dir() {
    let temp = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let home = temp.path();
    let store = home.join("store");
    let assets = home.join("assets");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("index.html"), "Fixture").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ac"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .args(["workspace", "serve"])
        .arg(&store)
        .arg(&assets)
        .args([
            "127.0.0.1:0",
            "http://127.0.0.1:4817",
            "--exit-on-stdin-close",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let stdout = BufReader::new(child.stdout.take().unwrap());
    let line = stdout.lines().next().unwrap().unwrap();
    let port: u16 = line
        .strip_prefix("Workspace listening on 127.0.0.1:")
        .and_then(|s| s.split_whitespace().next())
        .unwrap()
        .parse()
        .unwrap();
    let endpoint = format!("http://127.0.0.1:{port}/agent-company");
    let commander_key = store.join("commander.key");

    let apply = |key: &str, cred: &std::path::Path, command: Value| {
        let req = home.join(format!("{key}.json"));
        std::fs::write(&req, json!({"key": key, "command": command}).to_string()).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ac"))
            .env_clear()
            .env("HOME", home)
            .args(["workspace", "apply", &endpoint])
            .arg(cred)
            .arg(&req)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{key}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };

    apply(
        "reg",
        &commander_key,
        json!({"operation":"register","session":"main-mac","engine":"codex","provider_session":"mac-main-1","label":"main-mac"}),
    );
    let opened = apply(
        "open-mac",
        &commander_key,
        json!({"operation":"open","title":"Mac route","body":"Test","requirements":"1. Reply","session":null,"consumer":"commander"}),
    );
    let thread = opened["result"]["object"].as_str().unwrap().to_owned();
    let show = Command::new(env!("CARGO_BIN_EXE_ac"))
        .args(["workspace", "show", &endpoint])
        .arg(&commander_key)
        .output()
        .unwrap();
    let state: Value = serde_json::from_slice(&show.stdout).unwrap();
    let source = state["comments"][0]["source"].clone();
    apply(
        "comm",
        &commander_key,
        json!({"operation":"commission","role":"main","sessions":["main-mac"],"scope":{"kind":"company"},"capabilities":["create","work","manage","assess","publish"],"source":source,"reason":"Mac test"}),
    );
    let mint = Command::new(env!("CARGO_BIN_EXE_ac"))
        .args(["workspace", "key"])
        .arg(&store)
        .arg("main-mac")
        .output()
        .unwrap();
    assert!(mint.status.success());
    let main_key = store.join("credentials/main-mac.key");
    apply(
        "bind-mac",
        &main_key,
        json!({"operation":"bind","commission":"comm","generation":0,"session":"main-mac","reason":"Mac test","evidence":[{"reference":"test","observation":"ok"}]}),
    );

    let reply = Command::new(env!("CARGO_BIN_EXE_ac"))
        .env_clear()
        .env("HOME", home)
        .args(["workspace", "reply", &thread, "Reply via macOS fallback"])
        .output()
        .unwrap();
    assert!(
        reply.status.success(),
        "reply failed without XDG_RUNTIME_DIR: {}",
        String::from_utf8_lossy(&reply.stderr)
    );
    let run_dir = home.join(".local/state/agent-company/run");
    assert!(run_dir.join("replies").join(&thread).is_dir());

    drop(child.stdin.take());
    let _ = child.wait();
}
