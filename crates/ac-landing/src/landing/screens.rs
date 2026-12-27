use super::{Result, generated};
use serde_json::Value;
use std::path::Path;

mod capture;
pub use capture::{Stage, capture};
mod evidence;
mod invalid;
mod measure;
pub(super) use capture::prepare;
#[cfg(test)]
pub(super) use evidence::unavailable_for;
pub(super) use evidence::{read, summary, validate_reserved};
pub(super) use measure::Pair;
#[cfg(test)]
pub(super) use measure::fixture;

pub(super) fn missing(git: &Path, pair: &Pair, web: bool) -> Result<bool> {
    Ok(!generated::screens_ready(web, false)
        && !git.join("ac-screens").join(pair.merge).try_exists()?)
}

pub(super) fn changed(evidence: &Value) -> Option<bool> {
    evidence["images"]
        .as_array()
        .map(|images| !images.is_empty())
}

pub(super) fn requires_decision(evidence: &Value) -> bool {
    evidence["outcome"] == "capture unavailable" || changed(evidence).unwrap_or(false)
}

pub(super) fn illustrated(evidence: &Value, question: &Value) -> bool {
    let attached = evidence["images"].as_array().is_some_and(|expected| {
        question["images"]
            .as_array()
            .is_some_and(|ids| expected.iter().all(|image| ids.contains(&image["id"])))
    });
    generated::illustrated(changed(evidence), attached)
}

#[cfg(test)]
mod tests;
