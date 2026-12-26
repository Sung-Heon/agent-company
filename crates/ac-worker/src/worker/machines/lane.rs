use ac_agents::account::{Binding, label};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lane {
    profile: String,
    provider: String,
    pub(super) readable: bool,
    pub(super) listed: bool,
}

pub(super) fn profiled(agent: &str) -> bool {
    ac_agents::worker::worker(agent).is_some_and(|w| w.profile_arg.is_some() || w.name == "pi")
}

impl Lane {
    pub(super) fn read(binding: &Binding, listed: bool) -> Option<Self> {
        binding.route().map(|r| Self {
            profile: r.profile.clone(),
            provider: r.provider.clone(),
            readable: r.readable,
            listed,
        })
    }

    pub(super) fn plain(&self) -> bool {
        label(&self.profile) && label(&self.provider)
    }
}
