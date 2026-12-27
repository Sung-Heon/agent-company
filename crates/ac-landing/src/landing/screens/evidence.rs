use super::{
    invalid,
    measure::{Pair, bound, measure, validate_unavailable_files},
};
use crate::landing::{Result, generated};
use ac_agents::file_lock::FileLock;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn validate_saved(dir: &Path, pair: &Pair, saved: &Value) -> Result<Value> {
    if saved["outcome"] == "capture unavailable" {
        if !bound(saved, pair) {
            return Err(
                "Unavailable screen record no longer matches the tested integration".into(),
            );
        }
        if !unavailable(saved) {
            return Err("Incomplete or mixed unavailable screen record".into());
        }
        let retained = saved["retained"] == "before";
        if retained != dir.join("before").is_dir() {
            return Err(if retained {
                "Retained before photographs are missing"
            } else {
                "Retained before photographs have no matching obligation in screens.json"
            }
            .into());
        }
        validate_unavailable_files(dir, pair)?;
        return Ok(saved.clone());
    }
    let actual = measure(dir, pair, false)?;
    if &actual != saved {
        return Err(
            "Screen evidence no longer matches the tested integration and photographs".into(),
        );
    }
    Ok(actual)
}

pub(in crate::landing) fn validate_reserved(git: &Path, reserved: &Value) -> Result<()> {
    if reserved.is_null() {
        return Ok(());
    }
    let (Some(base), Some(head), Some(merge), Some(tree)) = (
        reserved["base"].as_str(),
        reserved["head"].as_str(),
        reserved["merge"].as_str(),
        reserved["tree"].as_str(),
    ) else {
        return Err("Reserved screen evidence has no tested integration".into());
    };
    let pair = Pair {
        base,
        head,
        merge,
        tree,
    };
    if let Some(reason) = invalid::read(git, &pair)? {
        return Err(reason.into());
    }
    let dir = git.join("ac-screens").join(merge);
    let saved: Value = serde_json::from_slice(&fs::read(dir.join("screens.json"))?)?;
    if &saved != reserved {
        return Err("Reserved screen evidence changed after merge confirmation".into());
    }
    validate_saved(&dir, &pair, reserved).map(|_| ())
}

pub(in crate::landing) fn summary(screens: &Value) -> String {
    let reason = screens["reason"]
        .as_str()
        .filter(|reason| !reason.trim().is_empty())
        .map(|reason| format!(" ({reason})"))
        .unwrap_or_default();
    format!("Screens {}{reason}", screens["outcome"])
}

fn unavailable(evidence: &Value) -> bool {
    let Some(object) = evidence.as_object() else {
        return false;
    };
    evidence["outcome"] == "capture unavailable"
        && evidence["reason"]
            .as_str()
            .is_some_and(|reason| !reason.trim().is_empty())
        && evidence
            .get("retained")
            .is_none_or(|retained| retained == "before")
        && object.keys().all(|key| {
            matches!(
                key.as_str(),
                "base" | "head" | "merge" | "tree" | "outcome" | "reason" | "retained"
            )
        })
}

pub(super) fn lock(git: &Path, pair: &Pair) -> Result<FileLock> {
    let parent = git.join("ac-screen-locks");
    fs::create_dir_all(&parent)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(parent.join(pair.merge))?;
    Ok(FileLock::wait(lock)?)
}

pub(in crate::landing) fn read(git: &Path, pair: &Pair, web: bool) -> Result<Value> {
    if let Some(reason) = invalid::read(git, pair)? {
        return Err(reason.into());
    }
    let dir = git.join("ac-screens").join(pair.merge);
    let evidence = if dir.try_exists()? {
        let saved: Value = serde_json::from_slice(&fs::read(dir.join("screens.json"))?)?;
        validate_saved(&dir, pair, &saved)?
    } else {
        Value::Null
    };
    if !generated::screens_ready(web, !evidence.is_null()) {
        return Err(format!(
            "Before continuing, run ac worker screens {} on the trusted Verify merge; capture may record its failure reason",
            pair.merge
        )
        .into());
    }
    Ok(evidence)
}

pub(super) fn unavailable_locked(git: &Path, pair: &Pair, reason: &str) -> Result<Value> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("Capture failure has no reason".into());
    }
    let parent = git.join("ac-screens");
    fs::create_dir_all(&parent)?;
    let dir = parent.join(pair.merge);
    if dir.try_exists()? {
        return read(git, pair, true);
    }
    let evidence = json!({
        "base":pair.base,
        "head":pair.head,
        "merge":pair.merge,
        "tree":pair.tree,
        "outcome":"capture unavailable",
        "reason":reason,
    });
    let out = tempfile::Builder::new()
        .prefix(&format!("{}.", pair.merge))
        .tempdir_in(&parent)?;
    fs::write(
        out.path().join("screens.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    match fs::rename(out.path(), &dir) {
        Ok(()) => Ok(evidence),
        Err(_) if dir.try_exists()? => read(git, pair, true),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
pub(in crate::landing) fn unavailable_for(git: &Path, pair: &Pair, reason: &str) -> Result<Value> {
    let _lock = lock(git, pair)?;
    unavailable_locked(git, pair, reason)
}
