use super::{
    super::store::{self, Phase},
    Build, Result, append_sample, confirmation, incident,
};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn thread_cpu() -> Option<Duration> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::time::{ClockId, DynamicClockId, clock_gettime_dynamic};
        clock_gettime_dynamic(DynamicClockId::Known(ClockId::ThreadCPUTime))
            .ok()?
            .try_into()
            .ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

// Linux reports nanoseconds runnable but waiting for a CPU in the second field.
fn run_queue_ns() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .ok()?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }
    #[cfg(not(target_os = "linux"))]
    None
}

fn measure(root: &Path) -> Result<(f64, Build)> {
    median(|| snapshot(root))
}

fn median<T>(mut read: impl FnMut() -> Result<(f64, T)>) -> Result<(f64, T)> {
    let mut samples = [read()?, read()?, read()?, read()?, read()?];
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let [_, _, middle, _, _] = samples;
    Ok(middle)
}

fn snapshot(root: &Path) -> Result<(f64, Build)> {
    let mut wall_us = BTreeMap::new();
    let mut thread_cpu_us = BTreeMap::new();
    let queued = run_queue_ns();
    let started_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|t| t.as_millis().try_into().ok());
    let mut cpu = thread_cpu();
    let start = Instant::now();
    let mut previous = start;
    let mut measured = |phase| {
        let end = Instant::now();
        let now = thread_cpu();
        let used = now.zip(cpu).and_then(|(a, b)| a.checked_sub(b));
        wall_us.insert(phase, (end - previous).as_micros() as u64);
        thread_cpu_us.insert(phase, used.map(|t| t.as_micros() as u64));
        previous = end;
        cpu = now;
    };
    let view = store::snapshot(
        root,
        store::Selection {
            session: None,
            viewer: None,
            task: None,
            kind: store::SnapshotKind::Full,
            screen: None,
            detail: true,
        },
        &mut measured,
    )?;
    measured(Phase::Finish);
    let ms = (previous - start).as_secs_f64() * 1000.0;
    let run_queue_us = queued
        .and_then(|before| run_queue_ns()?.checked_sub(before))
        .map(|ns| ns / 1000);
    Ok((
        ms,
        Build {
            started_unix_ms,
            run_queue_us,
            threads: view.threads.len(),
            comments: view.comments.len(),
            proposals: view.wiki.proposals.len(),
            wall_us,
            thread_cpu_us,
            confirmation: None,
        },
    ))
}

/// Upgrade hook: measure and append, degrading to a printed unknown on failure.
/// The pending marker was written before the units started serving and is
/// cleared only on success, so a repeat install reads unknown until its sample arrives.
pub(crate) fn measure_and_append(
    store: &Path,
    revision: &str,
    origin: Option<&str>,
    previous: Option<&Path>,
) {
    let (ms, mut build) = match measure(store) {
        Ok(sample) => sample,
        Err(error) => {
            eprintln!("perf measure skipped: {error}");
            return;
        }
    };
    build.confirmation = confirmation::measure(store, previous);
    let origin = origin.filter(|id| {
        let valid = incident::valid_origin(store, id).unwrap_or(true);
        if !valid {
            eprintln!(
                "Invalid AC_PERF_ORIGIN: task or source conversation is missing or mismatched ({id})"
            );
        }
        valid
    });
    if let Err(error) = append_sample(store, revision, ms, origin, Some(build)) {
        eprintln!("perf append skipped: {error}");
    }
}

#[cfg(test)]
mod tests;
