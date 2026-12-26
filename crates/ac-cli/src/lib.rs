pub mod workspace;

use ac_agents::storage;
use ac_journal::journal;
use ac_sessions::{conversations, slots};

#[cfg(test)]
#[path = "host_output/audit_tests.rs"]
mod audit_tests;

#[cfg(test)]
#[path = "../../ac-agents/src/testing/kept.rs"]
mod test_kept;

#[cfg(test)]
#[path = "testing/agent_words.rs"]
mod test_agent_words;

#[cfg(test)]
#[path = "../../ac-worker/src/testing/child.rs"]
mod test_child;

#[cfg(test)]
#[path = "../../ac-agents/src/testing/process.rs"]
pub mod test_process;
