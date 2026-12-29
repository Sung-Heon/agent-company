use super::facts;
use crate::worker::{
    machines::survey::{LOCAL, Survey, known_host, status, survey_with, write_local_server},
    rotation_generated::{self as rules, Mobility},
    this_machine::now_ms,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub fn start(root: &Path, base: Option<&str>) {
    let Some(base) = base.filter(|s| !s.is_empty()).map(str::to_owned) else {
        if let Some(host) = known_host(root) {
            let _ = write_local_server(root, &host, &status(root, None));
        }
        return;
    };
    let root = root.to_owned();
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            let due = last.as_ref().is_none_or(|(_, at): &(Local, Instant)| {
                rules::refresh_due(at.elapsed().as_secs())
            });
            let fresh = due.then(|| survey_with(&base).ok()).flatten();
            let failed = due && fresh.is_none();
            let after =
                step(&mut last, fresh, |host| facts::observe(host, now_ms())).unwrap_or(300);
            if due {
                let host = last
                    .as_ref()
                    .map(|((survey, _), _)| survey.host.clone())
                    .or_else(|| known_host(&root))
                    .unwrap_or_else(|| "This machine".into());
                let reading = status(&root, (!failed).then_some(base.as_str()));
                let _ = write_local_server(&root, &host, &reading);
            }
            if let Some(((survey, _), _)) = &mut last
                && let Some(members) = crate::worker::members::members(&base, now_ms())
            {
                survey.members = members;
            }
            if let Some((reading, _)) = &last
                && let Ok(mut tmp) = tempfile::NamedTempFile::new_in(&root)
                && serde_json::to_writer(&mut tmp, reading).is_ok()
            {
                let _ = tmp.persist(root.join(LOCAL));
            }
            std::thread::sleep(Duration::from_secs(after));
        }
    });
}

pub(super) type Local = (Survey, Vec<String>);

/// One pass of the controller's own reading. The survey asks Overlord and every CLI, so it keeps
/// its own cadence: a FRESH one replaces everything. Otherwise only the host's own facts are read
/// again by OBSERVE, keeping the survey's time and CLI readings. Returns the seconds until the
/// next pass when there is a reading to store, and nothing before the first survey succeeded.
pub(super) fn step(
    last: &mut Option<(Local, Instant)>,
    fresh: Option<Local>,
    observe: impl FnOnce(&str) -> facts::Facts,
) -> Option<u64> {
    match (fresh, &mut *last) {
        (Some(fresh), _) => *last = Some((fresh, Instant::now())),
        (None, Some(((s, _), _))) => s.machine = Some(observe(&s.host)),
        (None, None) => return None,
    }
    let ((survey, _), _) = last.as_ref()?;
    let mobility = survey
        .machine
        .as_ref()
        .map_or(Mobility::Unknown, |m| m.mobility);
    Some(rules::observe_after(mobility))
}
