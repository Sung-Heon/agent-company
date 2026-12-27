use super::Workspace;
use super::delivery::worker::{AGENT, STARTER};
use super::{
    seat_discovery::{TASK, pickup_through},
    seat_loop,
};
use crate::overlord::{Overlord, pane, until};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

#[path = "seat_discovery_test.rs"]
pub(crate) mod discovery;

#[path = "go_profiles.rs"]
mod go_profiles;

#[path = "codex_profile.rs"]
mod codex_profile;

#[path = "codex_paths.rs"]
mod codex_paths;
