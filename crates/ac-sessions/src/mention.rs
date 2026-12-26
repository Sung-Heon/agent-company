use crate::source_inventory::generated::{Mention, standing};
use ac_agents::Result;
use std::{collections::HashMap, path::Path};

/// The words every delivery notification starts with, followed by the delivery identity.
pub const NOTICE: &str = "Agent Company delivery";

pub const REMINDER: &str = "Unanswered messages on the workspace page. Reply on each conversation:";
const EARLIER_REMINDER: &str =
    "Unanswered commander messages on the workspace page. Reply on each conversation:";

fn is_reminder_alone(text: &str) -> bool {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| {
            !line.starts_with("<pasted_content") && !line.starts_with("</pasted_content")
        });
    let Some(first) = lines.next() else {
        return false;
    };
    [REMINDER, EARLIER_REMINDER].iter().any(|header| {
        first
            .strip_prefix(header)
            .is_some_and(|rest| rest.is_empty() || rest.trim_start().starts_with("- "))
    }) && lines.all(|line| line.starts_with("- "))
}

/// The identities a text names; providers wrap pasted text and overlord collapses whitespace,
/// so only the word sequence is matched.
pub fn named(text: &str) -> Vec<String> {
    let notice: Vec<&str> = NOTICE.split(' ').collect();
    if !notice.iter().all(|word| text.contains(word)) {
        return Vec::new();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut found = Vec::new();
    for window in words.windows(notice.len() + 1) {
        let (identity, lead) = window.split_last().expect("window is not empty");
        let end = identity
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(identity.len());
        let identity = &identity[..end];
        if lead == notice.as_slice() && !identity.is_empty() && !found.iter().any(|f| f == identity)
        {
            found.push(identity.to_owned());
        }
    }
    found
}

pub type Recorded = fn(&Path, &[String]) -> Result<Option<HashMap<String, Option<String>>>>;

/// Whether the store at `root` has a delivery table, and what it records about each delivery the
/// texts name, relative to the provider `session`; the conversation archive's one read of the
/// workspace store.
pub fn mentions(
    (root, recorded): (&Path, Recorded),
    session: &str,
    texts: &[String],
) -> Result<(bool, Vec<Vec<Mention>>)> {
    let names: Vec<Vec<String>> = texts.iter().map(|text| named(text)).collect();
    let known = recorded(root, &names.concat())?;
    let found = texts
        .iter()
        .zip(names)
        .enumerate()
        .map(|(at, (text, names))| {
            let reminded = is_reminder_alone(text).then(|| Mention {
                standing: standing(true, true, true),
                delivery: format!("reminder-{at}"),
            });
            let mention = |delivery: String| {
                let owner = known.as_ref().and_then(|known| known.get(&delivery));
                let own = owner.is_some_and(|owner| owner.as_deref() == Some(session));
                Mention {
                    standing: standing(known.is_some(), owner.is_some(), own),
                    delivery,
                }
            };
            names.into_iter().map(mention).chain(reminded).collect()
        });
    let found = found.collect();
    Ok((known.is_some(), found))
}

#[cfg(test)]
mod tests;
