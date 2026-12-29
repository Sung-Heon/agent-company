use super::task_time;
use super::types::Thread;
use super::{Goal, generated};
use crate::journal::generated::Phase;
use crate::journal::types::{Journal, Outcome, Report, Task};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub struct Candidate {
    pub task: String,
    pub title: String,
}

#[derive(Serialize)]
pub struct GoalOffer {
    pub goal: String,
    pub title: String,
    pub idle_since: Option<String>,
    pub idle_seconds: Option<u64>,
    pub candidates: Vec<Candidate>,
}

#[derive(Serialize)]
pub struct HeldWork {
    pub kind: &'static str,
    pub task: String,
    pub title: String,
    pub goal: String,
    pub grounds: String,
    pub by: String,
    pub resume_when: Option<String>,
    pub report: String,
}

#[derive(Serialize)]
pub struct IdleOffer {
    pub observed_at: String,
    pub goals: Vec<GoalOffer>,
    pub held: Vec<HeldWork>,
}

fn title_of(task: &Task) -> String {
    task.revisions
        .last()
        .map(|rev| rev.title.clone())
        .unwrap_or_else(|| task.id.clone())
}

fn latest_report(task: &Task) -> Option<&Report> {
    task.reports.iter().max_by_key(|r| &r.recorded_at)
}

fn idle_since(journal: &Journal, mission: &str) -> Option<(String, Option<u64>)> {
    let turned = |t: &&Task| {
        t.mission == mission && matches!(t.state.phase, Phase::Reported | Phase::Waiting)
    };
    let report = journal
        .tasks
        .iter()
        .filter(turned)
        .filter_map(latest_report)
        .filter(|r| matches!(r.outcome, Outcome::Delivered | Outcome::Waiting))
        .max_by_key(|r| &r.recorded_at)?;
    let seconds = match (
        task_time::seconds(&report.recorded_at),
        task_time::seconds(&journal.observed_at),
    ) {
        (Some(at), Some(now)) if at >= 0 && now >= 0 => Some(generated::idle_seconds(
            u64::try_from(at).unwrap_or(0),
            u64::try_from(now).unwrap_or(0),
        )),
        _ => None,
    };
    Some((report.recorded_at.clone(), seconds))
}

pub fn project<'a, C: 'a>(
    tx: &rusqlite::Connection,
    journal: &Journal,
    threads: impl IntoIterator<Item = &'a Thread<C>>,
    board: &[Goal],
) -> super::Result<IdleOffer> {
    let mut holds = HashMap::new();
    let work: HashMap<_, _> = board
        .iter()
        .flat_map(|g| &g.work)
        .map(|w| (w.task.as_str(), w))
        .collect();
    for thread in threads {
        if let Some(id) = super::threads::own_task(thread)
            && thread.hold_seconds > 0
        {
            holds.insert(id, super::threads::hold_detail(tx, &thread.id)?);
        }
    }
    let mut goals: Vec<GoalOffer> = Vec::new();
    let mut held: Vec<HeldWork> = Vec::new();
    let mut missions: Vec<&str> = journal.tasks.iter().map(|t| t.mission.as_str()).collect();
    missions.sort();
    missions.dedup();
    for mission in missions {
        let tasks: Vec<&Task> = journal
            .tasks
            .iter()
            .filter(|t| t.mission == mission)
            .collect();
        let title = journal
            .missions
            .iter()
            .find(|m| m.id == mission)
            .and_then(|m| m.revisions.last())
            .map(|rev| rev.title.clone())
            .unwrap_or_else(|| mission.to_owned());
        let (since, seconds) = match idle_since(journal, mission) {
            Some((at, secs)) => (Some(at), secs),
            None => (None, None),
        };
        let idle = since.is_some();
        let mut candidates = Vec::new();
        for task in &tasks {
            let hold = |kind, grounds: &str, by: &str, resume_when, report: &str| HeldWork {
                kind,
                task: task.id.clone(),
                title: title_of(task),
                goal: task.mission.clone(),
                grounds: grounds.to_owned(),
                by: by.to_owned(),
                resume_when,
                report: report.to_owned(),
            };
            if task.state.phase == Phase::Waiting
                && let Some(report) = latest_report(task)
                && report.outcome == Outcome::Waiting
                && !crate::journal::prerequisites::released(
                    task,
                    crate::journal::prerequisites::among(&journal.tasks),
                )
            {
                let next = report.resume_when.clone();
                held.push(hold(
                    "waiting",
                    &report.summary,
                    &report.actor,
                    next,
                    &report.id,
                ));
                continue;
            }
            let taken = task.current_sortie.is_some();
            if let Some(detail) = holds.get(task.id.as_str()) {
                let (reason, by) = match detail {
                    Some((reason, by)) => (reason.as_str(), by.as_str()),
                    None => ("기록 없음", "기록 없음"),
                };
                held.push(hold("hold", reason, by, None, ""));
                continue;
            }
            let row = work.get(task.id.as_str());
            if matches!(task.state.phase, Phase::Waiting | Phase::Ready)
                && let Some(blocked) = row.filter(|w| w.undecided)
            {
                held.push(hold("question", &blocked.standing, "", None, ""));
                continue;
            }
            let start = row.and_then(|w| w.start.as_ref());
            if let Some(start) = start {
                let next = Some(start.next.clone());
                held.push(hold(start.kind, &start.grounds, &start.by, next, ""));
            }
            let held_flag = start.is_some();
            let predecessor = row.is_none_or(|w| w.undecided);
            let ready = task.state.phase == Phase::Ready;
            if generated::offerable(idle, true, ready, taken, held_flag, predecessor) {
                candidates.push(Candidate {
                    task: task.id.clone(),
                    title: title_of(task),
                });
            }
        }
        candidates.sort_by(|a, b| a.task.cmp(&b.task));
        if idle && !candidates.is_empty() {
            goals.push(GoalOffer {
                goal: mission.to_owned(),
                title,
                idle_since: since,
                idle_seconds: seconds,
                candidates,
            });
        }
    }
    held.sort_by(|a, b| a.task.cmp(&b.task));
    Ok(IdleOffer {
        observed_at: journal.observed_at.clone(),
        goals,
        held,
    })
}
