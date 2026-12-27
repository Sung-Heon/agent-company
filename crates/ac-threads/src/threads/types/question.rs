use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AclEffect {
    pub source: String,
    pub service: String,
    pub port: u16,
    pub base_etag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<AclPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AclPreview {
    pub summary: String,
    pub diff: String,
    pub plan_digest: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupEffect {
    pub source: String,
    pub service: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    Acl(AclEffect),
    Setup(SetupEffect),
}

#[derive(Clone, Debug, Serialize)]
pub struct RuleView {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_changes_html: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rule_table: bool,
}
