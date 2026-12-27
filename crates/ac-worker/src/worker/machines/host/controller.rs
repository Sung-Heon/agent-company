use crate::{
    client,
    worker::{Result, seat::LandingLoad, seat_settings},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) struct Controller<'a> {
    pub(super) root: &'a Path,
    pub(super) endpoint: &'a str,
    pub(super) key: PathBuf,
    pub(super) host: &'a str,
    pub(super) main: String,
    pub(super) view: Value,
    pub(super) settings: seat_settings::Settings,
    pub(super) landing: LandingLoad,
}

impl Controller<'_> {
    /// A command under the administration key that names main as acting, as `pass` sends it.
    pub(super) fn administer(&self, key: String, command: Value) -> Result<Value> {
        let request = json!({"key":key,"acting":self.main,"command":command});
        let admin = self.root.join("administration.key");
        client::acting_call(
            self.endpoint,
            &admin,
            Some(&self.key),
            "commands",
            Some(&request),
        )
    }

    pub(super) fn command(&self, key: String, command: Value) -> Result<Value> {
        let request = json!({"key":key,"acting":null,"command":command});
        client::acting_call(self.endpoint, &self.key, None, "commands", Some(&request))
    }
}
