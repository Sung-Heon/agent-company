pub mod generated;
mod hook;
mod nudge;
pub mod overlord;
mod render;
mod store;
mod types;
mod unread;

pub enum Mark {
    Startup,
    Refresh,
    Dispatch,
}
pub use hook::{ask, connection, hand, mark, replies, validate_endpoint};
pub use overlord::host;
pub use store::{
    Backlog, Only, View, Within, check_report, given, held, hosts::reach::reach, of_session,
    pending_for, project, recorded, started, stopped_refreshed, tick,
};
pub use types::{Checks, Notices, Pending, Projection, UNKNOWN, told};
pub const RULES: &str = generated::RULES;

#[cfg(test)]
mod receipt_facts;

#[cfg(test)]
use store::receipt_fact_selected_ids;

#[test]
fn every_translated_rule_matches_its_lean_definition_on_every_sample() {
    crate::test_lean::compare("delivery", &[("delivery", generated::rule)]);
}
