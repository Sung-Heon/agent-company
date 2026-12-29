pub mod account;
mod adapter;
mod claude;
mod codex;
pub mod limit;
use codex::codex_state;
mod trust;
pub mod usage;
pub mod worker;

use crate::Result;
pub use adapter::{
    Agent, Decoded, Event, Hook, Located, Marks, Moment, ReceiptRow, Start, Turn, Vars,
};
use adapter::{required, text, told};
use serde_json::Value;

type Named = (&'static str, &'static dyn Agent);

static AGENTS: [Named; 2] = [("claude", &claude::Claude), ("codex", &codex::Codex)];

pub fn ids() -> impl Iterator<Item = &'static str> {
    AGENTS.iter().map(|(id, _)| *id)
}

pub fn agent(name: &str) -> Option<&'static dyn Agent> {
    AGENTS
        .iter()
        .find(|(id, _)| *id == name)
        .map(|(_, agent)| *agent)
}

fn owner(recorded: Option<&str>, event: &Event) -> Option<&'static Named> {
    let owns = |(id, agent): &&Named| {
        recorded.is_none_or(|name| *id == name) && agent.owns(&event.record["payload"])
    };
    AGENTS.iter().find(owns)
}

pub fn marks(recorded: Option<&str>, event: &Event) -> Marks {
    owner(recorded, event).map_or_else(Marks::default, |(_, agent)| {
        agent.marks(&event.record["payload"])
    })
}

pub fn closes(recorded: Option<&str>, event: &Event) -> bool {
    owner(recorded, event).is_some_and(|(_, agent)| agent.closes(&event.record["payload"]))
}

pub fn joins(event: &Event) -> bool {
    owner(None, event).is_some_and(|(_, agent)| agent.joins(&event.record["payload"]))
}

/// Whether journal admission may cite the event as a person's source. Codex events keep the
/// role-only rule until their origin migration; a Claude Code event needs a recorded human origin;
/// an event no adapter owns is never a source.
pub fn citable(recorded: Option<&str>, event: &Event) -> bool {
    let owner = owner(recorded, event).filter(|_| event.role == "user");
    owner.is_some_and(|(id, _)| event.origin == "user" || *id == "codex")
}

pub fn hook(event: &Value) -> Result<Option<Hook>> {
    let moment = match (event["hook_event_name"].as_str(), event["source"].as_str()) {
        (Some("UserPromptSubmit"), _) => Moment::Prompt,
        (Some("SessionStart"), Some("startup")) => Moment::Start,
        (Some("SessionStart"), Some("resume")) => Moment::Resume,
        (Some("SessionStart"), Some("clear")) => Moment::Clear,
        (Some("SessionStart"), Some("compact")) => Moment::Compact,
        (Some("SessionStart"), _) => Moment::Other,
        (Some("PostToolBatch"), _) => Moment::Boundary,
        (Some("PreToolUse"), _) => Moment::PreTool,
        (Some("Stop"), _) => Moment::Stop,
        _ => return Ok(None),
    };
    let text = |key: &str| event[key].as_str().filter(|text| !text.is_empty());
    let session = match (moment, text("session_id")) {
        (_, Some(session)) => session,
        (Moment::Other, None) => "",
        _ => return Err("missing session_id".into()),
    };
    let prompt = text("prompt").filter(|_| moment == Moment::Prompt);
    Ok(Some(Hook {
        moment,
        session: session.into(),
        turn: event["turn_id"].as_str().unwrap_or_default().into(),
        prompt: prompt.map(str::to_owned),
        transcript: text("transcript_path").map(str::to_owned),
        subagent: text("agent_id").is_some(),
    }))
}

#[cfg(test)]
mod tests;
