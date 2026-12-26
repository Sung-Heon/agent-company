use super::super::admission::{Admitted, CliRefusal, Evidence, admit, uses_credits};
use crate::worker::machines::lane::{Lane, profiled};
use crate::worker::machines::survey::{Profile, Reading, routed};
use crate::worker::rotation_generated as rules;
use crate::worker::rotation_generated::CliVerdict;

use crate::worker::opencode;

impl Reading {
    pub(super) fn routable(&self, agent: &str, models: &[String]) -> bool {
        rules::route_ready(routed(agent), self.free) && opencode::pair(agent, models).is_ok()
    }

    pub(super) fn admit(
        &self,
        agent: &str,
        models: &[String],
        skipped: bool,
        time: u64,
    ) -> Result<Admitted, CliRefusal> {
        let switch = if skipped {
            rules::Switch::Skipped
        } else {
            rules::Switch::On
        };
        let evidence = Evidence {
            uncounted: (routed(agent) && self.free)
                || (!uses_credits(agent)
                    && self.lane(agent).is_some_and(|l| !l.readable && l.listed)),
            quota: self.quota.as_ref(),
            other: self.other_quota.as_ref(),
            credits: self.credits.as_ref(),
        };
        let allowances = evidence.allowances(agent, models, time);
        admit(agent, switch, models, &allowances)
    }

    pub(super) fn fit(
        &self,
        agent: &str,
        models: &[String],
        skipped: bool,
        current: bool,
        time: u64,
    ) -> bool {
        self.admit(agent, models, skipped, time).is_ok()
            && self.configured == Some(true)
            && self.routable(agent, models)
            && current
            && !self.service_missing(current, time)
            && self.observer == Some(true)
            && self.profile == Profile::Recognized
    }

    pub(super) fn lane(&self, agent: &str) -> Option<&Lane> {
        self.route.as_ref().filter(|l| profiled(agent) && l.plain())
    }

    pub(super) fn service_missing(&self, current: bool, at: u64) -> bool {
        rules::service_missing(current, self.missing_cli_at, at)
    }
}

pub(super) fn availability(
    agent: &str,
    read: Option<&Reading>,
    models: &[String],
    skipped: bool,
    current: bool,
    at: u64,
) -> &'static str {
    let Some(r) = read else { return "No reading" };
    if r.service_missing(current, at) {
        return "CLI not found by the service";
    }
    if r.fit(agent, models, skipped, current, at) {
        return "Fit";
    }
    if !current {
        return "Stale or clock mismatch";
    }
    if skipped {
        return "Skipped";
    }
    match r.profile {
        Profile::Recognized => (),
        Profile::LoginRequired => return "Login required",
        Profile::Missing => return "CLI not found",
        Profile::Unverified => return "Login unverified",
        Profile::GoLogin => return "Go login",
        Profile::Unresolved => return "Profile not found",
        Profile::Auth => return "Profile auth unsupported",
        Profile::Own => return "Default sign-in overridden",
        Profile::Keyless => return "Provider key not set",
        Profile::Unchosen => return "Profile not chosen",
    }
    if !r.routable(agent, models) {
        return "No free-first model pair";
    }
    if r.lane(agent).is_some_and(|l| !l.readable && !l.listed) {
        return "Profile not allowed";
    }
    let allowance = r.admit(agent, models, skipped, at).map_err(|e| e.verdict);
    match (r.configured, r.observer, allowance) {
        (None, _, _) => "Unreadable configuration",
        (Some(false), _, _) => "Disabled, account mismatch or invalid model",
        (_, None, _) => "Observer unknown",
        (_, Some(false), _) => "Observer unavailable",
        (_, _, Err(CliVerdict::Exhausted)) => "Quota exhausted",
        (_, _, Err(_)) if r.quota.is_some() => "Quota expired",
        (_, _, Err(_)) => "Quota unknown",
        _ => "Unavailable",
    }
}
