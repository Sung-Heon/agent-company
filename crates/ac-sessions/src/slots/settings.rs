use super::{Result, generated};
use std::path::PathBuf;

pub fn root() -> Result<PathBuf> {
    match std::env::var_os("AC_SLOTS") {
        Some(path) => Ok(path.into()),
        None => Ok(
            PathBuf::from(std::env::var_os("HOME").ok_or("Set AC_SLOTS or HOME")?)
                .join(".cache/agent-company/slots"),
        ),
    }
}

pub(super) fn count() -> Result<usize> {
    let count = match std::env::var("AC_SLOT_COUNT") {
        Ok(text) => text.parse().map_err(|_| "AC_SLOT_COUNT must be a number")?,
        Err(_) => generated::default_slots(),
    };
    if !generated::valid_count(count) {
        return Err(format!("AC_SLOT_COUNT must be 1 to {}", generated::maximum_slots()).into());
    }
    Ok(usize::try_from(count)?)
}
