use super::{
    delivery::worker::STARTER,
    overlord::{Overlord, pane},
    seat_loop,
    server::Workspace,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

pub(crate) const TASK: &str = "ws-request-task";
/// The free form of `opencode-go/custom`, which the fixture service sets as its pair.
pub(crate) const FREE: &str = "opencode/custom-free";

pub(crate) fn worker_start(root: &Path, w: &Workspace, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ac"));
    command
        .args(["worker", "start"])
        .arg(&w.store)
        .arg(&w.endpoint)
        .arg(w.credential(STARTER))
        .args(args)
        .env_clear()
        .env("HOME", root)
        .env(
            "PATH",
            format!(
                "{}:{}:{}",
                root.join("bin").display(),
                crate::server::server_tools(root).display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .env("SHELL", "/bin/sh")
        .env("CODEX_HOME", root.join("codex-home"))
        .env("AC_SLOTS", root.join("slots"))
        .env("AC_SLOT_COUNT", "5")
        .env("AC_REPOSITORIES", root.join("repositories.json"))
        .env(
            "AC_OVERLORD",
            std::fs::read_to_string(root.join("overlord")).unwrap(),
        )
        .env("AC_SECRET", "hidden");
    command
}

pub(crate) fn pickup_through(
    cli: &str,
    before_start: impl FnOnce(&mut Workspace, &Overlord),
    before_enter: impl FnOnce(&Path, &Overlord, &Value),
) {
    let mut w = Workspace::empty();
    let root = w.directory.path().to_path_buf();
    seat_loop::project(&root);
    let stand = Overlord::start(&w, vec![]);
    install(&root, &stand, cli);
    w.start();
    seat_loop::ready_task(&w);
    w.apply(
        "other",
        "commander",
        json!({"operation":"discuss","target":{"kind":"task","id":TASK},"body":"Another discussion","session":null}),
    );
    stand.set(vec![pane(
        "%5",
        "shell",
        "",
        "running",
        json!({"pid":77,"started":5,"cwd":root.join("slots/1/tree")}),
    )]);
    before_start(&mut w, &stand);
    let started = worker_start(&root, &w, &["w5", TASK, "%1"])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let (_created, record) = super::delivery::worker_helpers::worker_record(&stand, TASK);
    assert_eq!(record["agent"], cli);
    assert_eq!(record["resume_report"], Value::Null);
    assert_eq!(stand.posts(201).len(), 1, "one window only");
    let entered = stand
        .posts(200)
        .into_iter()
        .find(|post| {
            post["text"]
                .as_str()
                .is_some_and(|text| text.contains(" worker enter "))
        })
        .unwrap();
    let entry_name = entered["text"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap()
        .to_owned();
    before_enter(&root, &stand, &record);
    enter(&root, &root, cli, &entry_name);
    w.stop();
}

pub(crate) fn install(root: &Path, stand: &Overlord, cli: &str) {
    let _ = fs::remove_file(root.join("agents.json"));
    fs::write(root.join("discovery"), "").unwrap();
    let (profile, content, provider) = match cli {
        "agy" => (
            ".gemini/google_accounts.json",
            json!({"active":"account-private"}),
            "google",
        ),
        "opencode" => (
            ".local/share/opencode/auth.json",
            json!({"opencode-go":{"key":"account-private"}}),
            "go",
        ),
        "muse" => (".config/muse/auth.json", json!({"fixture":true}), "muse"),
        _ => unreachable!(),
    };
    if cli == "opencode" {
        super::delivery::worker_helpers::opencode_login(root);
    } else if cli != "agy" {
        let file = root.join(profile);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content.to_string()).unwrap();
    }
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    let bin = root.join("bin").join(cli);
    fake(&bin);
    let mut extensions =
        vec![json!({"id":cli,"kind":"agent","builtin":true,"enabled":true,"missing_requires":[]})];
    let reset = now / 1000 + 600;
    let windows = match cli {
        "agy" => {
            json!([{"label":"5h","remaining":70,"resets_at":reset},{"label":"7d","remaining":1,"resets_at":reset}])
        }
        "muse" => {
            extensions.push(json!({"id":"muse-quota","kind":"quota","builtin":true,"enabled":true,"missing_requires":[]}));
            json!([{"label":"window","remaining":70,"resets_at":reset},{"label":"weekly","remaining":1,"resets_at":reset}])
        }
        "opencode" => go_windows(),
        _ => json!([{"remaining":70}]),
    };
    finish(stand, cli, provider, now, extensions, windows);
}

/// A stand-in CLI: Muse usage, the OpenCode model list (`opencode/custom-free` and its Go form
/// unless `$HOME/models` replaces it), and otherwise a record of how it was entered.
pub(crate) fn fake(bin: &Path) {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    let allowance = json!({"asOfMs":now,"window":{"usedPercent":2,"resetsAtMs":now+600000},"weekly":{"usedPercent":99,"resetsAtMs":now+700000}});
    crate::fixture::executable::script(
        bin,
        format!(
            r#"#!/bin/sh
if [ "$1 $2" = "login --status" ]; then
  [ "$AGY_CLI_FORCE_FILE_TOKEN_STORAGE" = "1" ] || exit 8
  printf '%s\n' 'Signed in as account-private (Google OAuth).'
elif [ "$1 $2" = "usage --json" ]; then
  echo probe >> "$HOME/checks"
  echo '{{"allowance":{allowance}}}'
elif [ "$1" = "models" ]; then
  echo "$PWD $*" >> "$HOME/model-checks"
  printf '%s' "$OPENCODE_CONFIG_CONTENT" > "$HOME/model-config"
  if [ -e "$HOME/models" ]; then
    while IFS= read -r line; do echo "$line"; done < "$HOME/models"
  else
    printf '%s\n' opencode/custom-free opencode-go/custom opencode-go/kimi-k3
  fi
else
  if [ -n "$OPENCODE_CONFIG_CONTENT" ]; then
    printf '%s' "$OPENCODE_CONFIG_CONTENT" > .worker/config
  fi
  printf '%s\n' "$HOME" "$PWD" "$@" > .worker/seen
fi
"#
        ),
    );
}

fn finish(
    stand: &Overlord,
    cli: &str,
    provider: &str,
    now: u64,
    extensions: Vec<Value>,
    windows: Value,
) {
    stand.extensions(extensions);
    let id = if cli == "muse" {
        "muse:ffbc2dfc402782325da7".to_owned()
    } else {
        format!("{provider}:1a40d318853e04e906f7")
    };
    let mut accounts = Vec::new();
    if cli == "opencode" {
        accounts.push(
            json!({"id":"go:pi","provider":"go","updated_at":now,"windows":[{"remaining":0}]}),
        );
    }
    let mut card =
        json!({"id":id,"provider":provider,"updated_at":now,"windows":windows,"gemini":cli=="agy"});
    if cli == "agy" {
        card["other_windows"] = json!([
            {"label":"7d","remaining":0,"resets_at":now / 1000 + 600},
            {"label":"5h","remaining":90,"resets_at":now / 1000 + 600}
        ]);
    }
    accounts.push(card);
    stand.quotas(json!({"accounts":accounts}));
}

pub(crate) fn go_windows() -> Value {
    json!([{"label":"5h","remaining":70},{"label":"7d","remaining":30},{"label":"month","remaining":50}])
}

fn try_enter(root: &Path, name: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ac"))
        .args(["worker", "enter", name])
        .env("AC_SLOTS", root.join("slots"))
        .env("HOME", root.join("wrong"))
        .env("PATH", "/usr/bin:/bin")
        .env("TMUX_PANE", "%5")
        .output()
        .unwrap()
}

pub(crate) fn enter(root: &Path, home: &Path, cli: &str, name: &str) {
    let tree = root.join("slots/1/tree");
    let files = tree.join(".worker");
    let login = home.join(".local/share/opencode/opencode.db");
    if cli == "opencode" {
        set_go_key(&login, "another");
        assert_login_refused(root, name);
        set_go_key(&login, "account-private");
    }
    let output = try_enter(root, name);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let seen = fs::read_to_string(files.join("seen")).unwrap();
    if cli == "opencode" {
        // The free model is pinned, and the Go provider opens only with a known positive balance.
        let mut expected =
            json!({"model":FREE,"small_model":FREE,"enabled_providers":["opencode"]});
        if !root.join("free-only").exists() {
            expected["enabled_providers"] = json!(["opencode", "opencode-go"]);
        }
        // The pinned models were listed before the slot was claimed, standalone as the start
        // runs only for a database login.
        let checks = fs::read_to_string(home.join("model-checks")).unwrap();
        let mut listings = checks.lines();
        assert!(
            listings.all(|l| l.ends_with(" models --standalone")),
            "{checks}"
        );
        let config: Value =
            serde_json::from_slice(&fs::read(files.join("config")).unwrap()).unwrap();
        assert_eq!(config, expected);
    }
    let flags = match cli {
        "agy" => "--model\ngemini-helium-high\n--dangerously-skip-permissions\n-i".to_owned(),
        "opencode" => "--auto\n--standalone\n--prompt".to_owned(),
        "muse" => {
            assert!(!root.join("checks").exists());
            format!("--yolo\n--workspace\n{}", tree.display())
        }
        _ => unreachable!(),
    };
    assert_eq!(
        seen,
        format!(
            "{}\n{}\n{flags}\nRead the file {}/.ac/prompt.txt and do what it says.\n",
            home.display(),
            tree.display(),
            files.display()
        )
    );
    assert!(
        !root
            .join(".config/agent-company/worker-agents.json")
            .exists()
    );
}

pub(crate) fn assert_login_refused(root: &Path, name: &str) {
    let output = try_enter(root, name);
    let files = root.join("slots/1/tree/.worker");
    for file in ["config", "seen", ".ac/entered"] {
        let missing = fs::read_to_string(files.join(file)).unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound, "{file}");
    }
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.code() == Some(2) && error.contains("login does not match"),
        "{output:?}"
    );
}

pub(crate) fn set_go_key(login: &Path, key: &str) {
    let db = rusqlite::Connection::open(login).unwrap();
    let value = json!({"type":"key","key":key}).to_string();
    let set = "UPDATE credential SET value=?1 WHERE integration_id='opencode-go' AND active=1";
    assert_eq!(db.execute(set, [value]).unwrap(), 1);
}
