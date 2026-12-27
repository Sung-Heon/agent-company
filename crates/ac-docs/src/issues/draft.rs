use super::{Result, generated, markdown};
use crate::storage::digest as hash;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub(super) key: String,
    title: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    pub(super) expected: Option<String>,
    #[serde(skip)]
    body: String,
}

pub(super) fn draft_facts(draft: &Draft) -> Result<generated::Facts> {
    markdown::facts(
        !draft.title.trim().is_empty(),
        draft
            .labels
            .iter()
            .any(|label| label.eq_ignore_ascii_case("design")),
        &draft.body,
    )
}

pub(super) fn read_draft(path: &Path) -> Result<Draft> {
    let content = fs::read_to_string(path)?;
    let (metadata, body) = crate::frontmatter::parse(&content)?;
    let mut draft: Draft = metadata
        .ok_or("draft must begin with YAML frontmatter; run ac issues template work or design")?;
    if draft.key.is_empty()
        || draft.key.len() > 128
        || !draft
            .key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err("key must contain 1 to 128 ASCII letters, digits, dots, underscores, or hyphens; reuse it when recovering the same write".into());
    }
    if draft
        .labels
        .iter()
        .any(|s| s.trim().is_empty() || s.trim() != s)
    {
        return Err("labels must contain nonblank names without surrounding whitespace".into());
    }
    draft.labels = draft
        .labels
        .into_iter()
        .map(|label| label.to_lowercase())
        .collect();
    draft.labels.sort_by_key(|s| s.to_lowercase());
    if draft
        .labels
        .windows(2)
        .any(|pair| pair[0].eq_ignore_ascii_case(&pair[1]))
    {
        return Err("labels must be distinct".into());
    }
    draft.body = body.trim().into();
    Ok(draft)
}

pub(super) fn payload(draft: &Draft) -> Value {
    json!({"title":draft.title, "labels":draft.labels, "body":format!("{}\n\n<!-- ac-write:{} -->", draft.body, hash(draft.key.as_bytes()))})
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
