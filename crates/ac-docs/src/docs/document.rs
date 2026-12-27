use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Violation {
    pub rule: String,
    pub message: String,
}

impl Violation {
    pub(super) fn new(rule: &str, message: &str) -> Self {
        Self {
            rule: rule.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub path: PathBuf,
    pub errors: Vec<Violation>,
}

pub(super) fn select(paths: &[PathBuf], every: bool) -> io::Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    for path in paths {
        collect(path, every, &mut files)?;
    }
    if files.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no documents selected; provide a file or a directory containing the checked kind",
        ));
    }
    Ok(files)
}

fn collect(path: &Path, every: bool, files: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if !entry.file_type()?.is_symlink()
                && !entry.file_name().as_encoded_bytes().starts_with(b".")
            {
                collect(&entry.path(), every, files)?;
            }
        }
    } else if metadata.is_file() && (every || path.extension().is_some_and(|value| value == "md")) {
        files.insert(path.canonicalize()?);
    }
    Ok(())
}

pub(super) fn read<'a>(doc: &'a Value, path: &[&str]) -> &'a Value {
    path.iter()
        .try_fold(doc, |value, key| value.get(*key))
        .unwrap_or(&Value::Null)
}

pub(super) fn nonempty_text(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.trim_matches([' ', '\t', '\r', '\n']).is_empty())
}

pub(super) fn choice(value: &Value, allowed: &[&str]) -> bool {
    value.as_str().is_some_and(|text| allowed.contains(&text))
}

pub(super) fn texts(value: &Value, minimum: usize) -> bool {
    value
        .as_array()
        .is_some_and(|values| values.len() >= minimum && values.iter().all(nonempty_text))
}

pub(super) fn suffix_free(value: &Value, suffixes: &[&str]) -> bool {
    value.as_str().is_some_and(|name| {
        let name = name.to_ascii_lowercase();
        !suffixes.iter().any(|suffix| name.ends_with(suffix))
    })
}

pub(super) fn at_most(value: &Value, limit: u64) -> bool {
    value.as_u64().is_some_and(|size| size <= limit)
}

pub(super) fn known_keys(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.keys().all(|key| allowed.contains(&key.as_str())))
}
