use super::{Result, Route};
use std::path::Path;

pub type ProviderKeys<'a> = &'a dyn Fn(&Path, &str, &str) -> Option<String>;

pub(super) struct Identity {
    pub(super) account: String,
    pub(super) opencode_db: bool,
    pub(super) route: Option<Route>,
    pub(super) secret: Option<(String, String)>,
}

impl Identity {
    pub(super) fn plain(account: String, opencode_db: bool) -> Self {
        Self {
            account,
            opencode_db,
            route: None,
            secret: None,
        }
    }
}

pub(super) fn identity(provider: &str, digest: &[u8]) -> Result<String> {
    let mut identity = format!("{provider}:");
    for byte in &digest[..10] {
        use std::fmt::Write;
        write!(identity, "{byte:02x}")?;
    }
    Ok(identity)
}
