mod agents;
pub mod copy;
pub mod file_lock;
pub mod frontmatter;
pub mod host_output;
pub mod provider;
pub mod runner;
pub mod storage;
pub use agents::*;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[cfg(test)]
#[path = "testing/process.rs"]
pub mod test_process;
