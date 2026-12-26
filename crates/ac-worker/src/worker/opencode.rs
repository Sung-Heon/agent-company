use super::{
    Result,
    accounts::{self, Quota},
    overlord, rotation_generated, seat_settings,
    this_machine::now_ms,
};
use serde_json::{Value, json};

/// The installation's free-first OpenCode pair: `opencode/NAME-free` and `opencode-go/NAME`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pair {
    pub free: String,
    pub go: String,
}

impl Pair {
    pub(super) fn parse(free: &str, go: &str) -> Result<Self> {
        let name = go
            .strip_prefix("opencode-go/")
            .filter(|n| {
                seat_settings::plain(n)
                    && !n.contains(['/', '#'])
                    && !n.contains(char::is_whitespace)
            })
            .ok_or("OpenCode model pair must name one opencode-go/NAME model without a variant")?;
        if free != format!("opencode/{name}-free") {
            return Err(format!("OpenCode pair must name opencode/{name}-free beside {go}").into());
        }
        Ok(Self {
            free: free.into(),
            go: go.into(),
        })
    }

    pub(super) fn entry_config(
        &self,
        binding: &ac_agents::account::Binding,
        listed: bool,
        snapshot: Option<&Value>,
    ) -> Value {
        self.config(rotation_generated::go_fallback(
            listed,
            go_quota(binding, snapshot).is_ok(),
        ))
    }

    pub(super) fn go_ref(&self) -> (&'static str, &str) {
        (
            "opencode-go",
            self.go.strip_prefix("opencode-go/").unwrap_or(&self.go),
        )
    }

    pub(super) fn free_ref(&self) -> (&'static str, &str) {
        (
            "opencode",
            self.free.strip_prefix("opencode/").unwrap_or(&self.free),
        )
    }

    /// Pins the free model for the session and its small tasks, and enables the Go provider only
    /// when `fallback` holds. A provider's other models stay listed: OpenCode 2.5.1 ignores
    /// `whitelist`, so the pinned model and the pre-start check are the defence.
    pub(super) fn config(&self, fallback: bool) -> Value {
        let providers = if fallback {
            json!(["opencode", "opencode-go"])
        } else {
            json!(["opencode"])
        };
        json!({"model": self.free, "small_model": self.free, "enabled_providers": providers})
    }
}

pub(super) fn go_quota(
    binding: &ac_agents::account::Binding,
    snapshot: Option<&Value>,
) -> std::result::Result<Quota, String> {
    let feed = snapshot.ok_or("Go quota feed is unavailable")?;
    let account = accounts::matching_account(accounts::accounts(feed), binding.account(), "go")
        .map_err(|reason| format!("the Go account {reason}"))?;
    let quota =
        accounts::observed(account, now_ms()).map_err(|reason| format!("the Go {reason}"))?;
    if quota.positive {
        Ok(quota)
    } else {
        Err("Go balance is exhausted".to_owned())
    }
}

/// Only a Go model checked in the listing can be a fallback. Read before verifying the login
/// so the network wait cannot hide a change of login.
pub(super) fn entry_quotas(record: &Value) -> Option<Value> {
    if record["agent"] != "opencode" || record["go_fallback"] != true {
        return None;
    }
    overlord::quotas(record["quota_base"].as_str()?).ok()
}

pub(super) fn pair(cli: &str, models: &[String]) -> Result<Option<Pair>> {
    match models {
        _ if cli != "opencode" => Ok(None),
        [free, go] => Pair::parse(free, go).map(Some),
        _ => {
            Err("Automatic OpenCode needs opencode/NAME-free, opencode-go/NAME in Settings".into())
        }
    }
}

pub(super) fn entry_config(
    binding: Option<&ac_agents::account::Binding>,
    pair: Option<&Pair>,
    record: &Value,
    snapshot: Option<&Value>,
) -> Option<Value> {
    let binding = binding?;
    let pair = pair?;
    Some(pair.entry_config(binding, record["go_fallback"] == true, snapshot))
}

pub(super) fn record_fallback(
    record: &mut Value,
    config: Option<&Value>,
    write: impl FnOnce(&str, String) -> Result<()>,
) -> Result<()> {
    let Some(config) = config else {
        return Ok(());
    };
    let fallback = config["enabled_providers"]
        .as_array()
        .is_some_and(|providers| providers.iter().any(|p| p == "opencode-go"));
    record["entry_go_fallback"] = json!(fallback);
    write("worker.json", record.to_string())
}

const LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

fn missing<'a>(listing: &str, pair: &'a Pair, fallback: bool) -> Option<&'a str> {
    let lines: Vec<_> = listing.lines().map(str::trim).collect();
    [
        Some(pair.free.as_str()),
        fallback.then_some(pair.go.as_str()),
    ]
    .into_iter()
    .flatten()
    .find(|model| !lines.contains(model))
}

pub(super) fn check(
    binding: &ac_agents::account::Binding,
    pair: &Pair,
    fallback: bool,
) -> std::result::Result<(), String> {
    let cwd = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut command = binding.command("opencode").map_err(|e| e.to_string())?;
    command
        .current_dir(cwd.path())
        .arg("models")
        .args(binding.opencode_db().then_some("--standalone"))
        .env("OPENCODE_CONFIG_CONTENT", pair.config(fallback).to_string());
    let listing = ac_agents::runner::bounded_for(command, &[], LIMIT)
        .map_err(|e| format!("model list unavailable: {e}"))?;
    match missing(&String::from_utf8_lossy(&listing), pair, fallback) {
        Some(model) => Err(format!("model mismatch: {model} is not listed")),
        None => Ok(()),
    }
}

#[test]
fn only_an_exact_line_for_each_pinned_model_passes() {
    let pair = Pair::parse(
        "opencode/deepseek-v4.1-flash-free",
        "opencode-go/deepseek-v4.1-flash",
    )
    .unwrap();
    let both = "opencode/deepseek-v4.1-flash-free\nopencode-go/deepseek-v4.1-flash\n";
    assert_eq!(missing(both, &pair, true), None);
    assert_eq!(
        missing("opencode/deepseek-v4.1-flash-free\n", &pair, false),
        None
    );
    assert_eq!(
        missing("opencode/deepseek-v4.1-flash-free\n", &pair, true),
        Some("opencode-go/deepseek-v4.1-flash")
    );
    for listing in [
        "",
        "opencode/deepseek-v4.1-flash-free-2\n",
        "opencode/deepseek-v4.1-flash\n",
        "x opencode/deepseek-v4.1-flash-free\n",
    ] {
        assert_eq!(
            missing(listing, &pair, false),
            Some("opencode/deepseek-v4.1-flash-free"),
            "{listing}"
        );
    }
}
