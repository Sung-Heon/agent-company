pub mod workspace;

use ac_agents::{host_output, storage};
use ac_journal::journal;
use ac_sessions::{conversations, slots};

#[cfg(test)]
#[path = "../../ac-agents/src/testing/lean.rs"]
mod test_lean;

#[cfg(test)]
#[path = "host_output/audit_tests.rs"]
mod audit_tests;

#[cfg(test)]
#[path = "testing/agent_words.rs"]
mod test_agent_words;

#[cfg(test)]
#[path = "../../ac-worker/src/testing/child.rs"]
mod test_child;

#[cfg(test)]
#[path = "../../ac-agents/src/testing/process.rs"]
mod test_process;
#[cfg(test)]
use test_process as process_support;
