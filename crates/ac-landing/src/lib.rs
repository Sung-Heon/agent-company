pub mod landing;
pub mod look;

use ac_agents::{Result, host_output, storage};
use ac_board::board::{self, schedule};
use ac_delivery::delivery;
use ac_journal::journal;
use ac_sessions::slots;
use ac_threads::threads::{
    self, authority, conversation, credentials, drafts, generated, lifecycle, messages,
    repositories, session_list, task_time, types,
};
use ac_worker::{client, worker};

#[cfg(test)]
use ac_threads::threads::{amendments, promises};

#[cfg(test)]
#[path = "../../ac-agents/src/testing/lean.rs"]
mod test_lean;

#[cfg(test)]
#[path = "../../ac-agents/src/testing/kept.rs"]
mod test_kept;

#[cfg(test)]
#[path = "../../ac-agents/src/testing/process.rs"]
mod test_process;

#[test]
fn every_translated_rule_matches_its_lean_definition_on_every_sample() {
    test_lean::compare("landing", &[("landing", landing::generated::rule)]);
}
