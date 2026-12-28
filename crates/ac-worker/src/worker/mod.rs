use super::{Result, client, credentials, delivery::overlord};
use crate::slots;

mod accounts;
pub mod admission;
pub mod commands;
mod cron;
mod cron_limit;
mod cron_observe;
mod cron_recovery;
mod cron_work;
mod enter;
mod exit_summary;
mod fresh;
pub mod generated;
mod help;
pub mod holdings;
mod launch;
mod ledger;
mod limit_recovery;
pub mod machines;
mod members;
pub mod next;
mod next_create;
pub mod notices;
mod opencode;
mod outcome;
mod pane;
mod pass;
pub mod pi_setup;
mod progress;
mod prompt;
pub mod reclaim;
pub mod resume;
mod rotation;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod rotation_generated;
mod seat;
pub mod seat_settings;
pub mod selection;
mod shortcut;
mod slot_files;
mod start;
mod sweep;
pub mod this_machine;
mod trust_alert;
pub mod usage;
mod view;
pub mod wake_files;
mod window;

#[cfg(all(test, target_os = "linux"))]
mod slot_reuse_tests;

pub use prompt::{continue_from, handoff_branch};
pub use this_machine::base;
pub use view::repository;

#[test]
fn every_translated_rule_matches_its_lean_definition_on_every_sample() {
    crate::test_lean::compare(
        "worker",
        &[
            ("worker", generated::rule),
            ("rotation", rotation_generated::rule),
        ],
    );
}
