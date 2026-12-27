use super::{Record, SubagentExpected, label};
use serde_json::Value;

pub(super) fn subagent_expected(part: &Value) -> Option<SubagentExpected> {
    let arguments = match &part["arguments"] {
        Value::Object(_) => &part["arguments"],
        Value::String(text) => {
            let parsed: Value = serde_json::from_str(text).ok()?;
            return subagent_arguments(&parsed);
        }
        _ => return None,
    };
    subagent_arguments(arguments)
}

fn subagent_arguments(arguments: &Value) -> Option<SubagentExpected> {
    for (field, mode) in [("tasks", "parallel"), ("chain", "chain")] {
        if let Some(items) = arguments[field]
            .as_array()
            .filter(|items| !items.is_empty())
        {
            let agents = items
                .iter()
                .map(|item| {
                    item["agent"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>()?;
            return Some(SubagentExpected {
                mode: mode.into(),
                agents,
            });
        }
    }
    let agent = arguments["agent"]
        .as_str()
        .filter(|name| !name.is_empty())?;
    arguments["task"].as_str()?;
    Some(SubagentExpected {
        mode: "single".into(),
        agents: vec![agent.into()],
    })
}

pub(super) fn pi_usage(v: &Value) -> Record {
    let key = v["id"].as_str().filter(|key| !key.is_empty());
    let provider = v["provider"].as_str().filter(|name| !name.is_empty());
    let model = v["model"].as_str().filter(|name| !name.is_empty());
    let usage = &v["usage"];
    let (Some(key), Some(provider), Some(model)) = (key, provider, model) else {
        return Record::Gap;
    };
    let counts = ["input", "cacheRead", "cacheWrite", "output"].map(|field| usage[field].as_u64());
    if counts.iter().any(Option::is_none) {
        return Record::Gap;
    }
    Record::Message {
        key: format!("auxiliary:{key}"),
        model: label(&Value::String(model.into())),
        provider: label(&Value::String(provider.into())),
        counts,
        gap: false,
        opens: Vec::new(),
    }
}
