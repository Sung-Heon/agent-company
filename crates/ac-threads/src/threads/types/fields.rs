use crate::threads::generated::Idle;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Task {
        id: String,
    },
    Mission {
        id: String,
    },
    Session {
        id: String,
    },
    Main,
    Document {
        id: String,
        reference: String,
        version: String,
        anchor: Option<String>,
    },
}
impl Target {
    pub fn key(&self) -> String {
        match self {
            Self::Task { id } => format!("task:{id}"),
            Self::Mission { id } => format!("mission:{id}"),
            Self::Session { id } => format!("session:{id}"),
            Self::Main => "main".into(),
            Self::Document { id, .. } => format!("document:{id}"),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    Company,
    Target { key: String },
}

impl Scope {
    pub fn covers(&self, target: Option<&str>) -> bool {
        match self {
            Self::Company => true,
            Self::Target { key } => target == Some(key.as_str()),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Authority {
    Commander,
    Grant { id: String },
    Commission { id: String, generation: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    Owner,
    Main,
    Commander,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    content = "id",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum QuestionSubject {
    Wiki(String),
    Thread(String),
    Issue(String),
}

/// How a standing condition reads: nothing to do, something a person or an owner should look
/// at, or not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    Attention,
    Unknown,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Attention => "attention",
            Self::Unknown => "unknown",
        }
    }
    pub fn named(name: &str) -> Self {
        match name {
            "ok" => Self::Ok,
            "attention" => Self::Attention,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    pub subject: String,
    pub level: Level,
    pub summary: String,
}

#[derive(Debug, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingEdit {
    pub reporter: String,
    // Null identifies the first report. A missing version is a malformed edit.
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    pub report_sequence: Option<u64>,
    pub present: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerLimit {
    pub kind: String,
    pub after_seq: u64,
    pub failed_at: u64,
    pub finished_at: u64,
    pub retry_after_ms: Option<u64>,
    pub provider_session: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerIdle {
    pub provider_session: String,
    pub finished_at: u64,
    pub stage: Idle,
}
