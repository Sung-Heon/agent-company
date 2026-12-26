use super::{
    Result, dangling, generated, observed,
    premortem::{self, Latest},
};
use crate::board::{
    self,
    types::{QuestionView, Thread},
};
use crate::journal::Journal;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

use super::goal_check_types::LATE_AFTER;
pub use super::goal_check_types::{CheckItem, GoalCheck, Hold, Move};

fn unobserved(at: Option<String>, uncertain: bool) -> GoalCheck {
    GoalCheck {
        state: if uncertain { "uncertain" } else { "unobserved" },
        at,
        ..GoalCheck::default()
    }
}

fn activity(
    db: &Connection,
    task: &str,
    since: Option<&str>,
    fallback: Option<&str>,
) -> Result<Option<Move>> {
    Ok(db
        .query_row(
            "SELECT id,thread,actor,recorded_at FROM workspace_comments
             WHERE thread=?1 AND (recorded_at>=?2 OR id=?3) AND actor!='controller'
               AND COALESCE(json_extract(source,'$.kind'),'') NOT IN ('report_notice','wait_notice','landing_review')
             ORDER BY recorded_at>=?2 DESC, recorded_at DESC, sequence DESC LIMIT 1",
            rusqlite::params![task, since, fallback],
            |r| {
                Ok(Move {
                    id: r.get(0)?,
                    thread: r.get(1)?,
                    by: r.get(2)?,
                    at: r.get(3)?,
                })
            },
        )
        .optional()?)
}

fn hold(db: &Connection, pause: &Value) -> Result<Option<Hold>> {
    if !pause.is_object() {
        return Ok(None);
    }
    let text = |key: &str| {
        pause[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let question = text("question");
    let thread = question
        .as_deref()
        .map(|id| {
            db.query_row(
                "SELECT thread FROM workspace_questions WHERE id=?1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()
        })
        .transpose()?
        .flatten();
    let hold = Hold {
        reason: text("hold"),
        by: text("by"),
        question,
        respondent: text("respondent"),
        answer: text("answer"),
        state: text("state"),
        thread,
    };
    Ok((hold != Hold::default()).then_some(hold))
}

fn checks_then_reports(sample: &Value) -> impl Iterator<Item = &Value> {
    let kept = ["checks", "reports"].map(|bucket| sample[bucket].as_object());
    kept.into_iter().flatten().flat_map(|rows| rows.values())
}

fn overdue(at: Option<&str>, now: Option<time::OffsetDateTime>) -> bool {
    let age = at
        .and_then(crate::board::task_time::timestamp)
        .zip(now)
        .and_then(|(at, now)| u64::try_from((now - at).whole_seconds()).ok());
    age.is_none_or(|age| age > generated::period() + LATE_AFTER)
}

pub(crate) fn read_goal(
    db: &Connection,
    sample: Option<&Value>,
    goal: &str,
    observed_at: &str,
    uncertain: bool,
) -> Result<GoalCheck> {
    let Some(sample) = sample else {
        return Ok(unobserved(None, uncertain));
    };
    let at = sample["at"].as_str().map(str::to_owned);
    let now = crate::board::task_time::timestamp(observed_at);
    let stale = overdue(at.as_deref(), now);
    let goal_value = &sample["goals"][goal];
    if goal_value.is_null() {
        let mut check = unobserved(None, uncertain);
        if stale && !uncertain {
            check.state = "stale";
        }
        return Ok(check);
    }
    let whole = ["checks", "reports", "departures"]
        .iter()
        .all(|part| sample[part].is_object());
    let Some(open) = goal_value["open"].as_object().filter(|_| whole) else {
        return Ok(unobserved(at, true));
    };
    let mut check = unobserved(at, uncertain);
    let mut covered = HashSet::new();
    let mut watching = false;
    let mut seen = HashSet::new();
    for row in checks_then_reports(sample).filter(|row| row["goal"] == goal) {
        let task = row["task"].as_str().unwrap_or_default().to_owned();
        if !seen.insert(task.clone()) {
            continue;
        }
        if !task.is_empty() && open.contains_key(&task) {
            covered.insert(task.clone());
        }
        let lead = activity(
            db,
            &task,
            row["since"].as_str(),
            row["latest_main_comment"].as_str(),
        )?;
        match row["state"].as_str().unwrap_or_default() {
            "watching" => watching = true,
            "paused" => check.paused += 1,
            state => {
                check.stalled += 1;
                if state == "awaiting route" {
                    check.unrouted += 1;
                }
                check.silent += u64::from(lead.is_none());
            }
        }
        let mut held = hold(db, &row["pause"])?;
        if let Some(held) = &mut held
            && held.thread.is_none()
        {
            held.thread = (!task.is_empty()).then(|| task.clone());
        }
        check.items.push(CheckItem {
            task,
            state: row["state"].as_str().unwrap_or("unknown").to_owned(),
            since: row["since"].as_str().map(str::to_owned),
            next: row["next"].as_str().map(str::to_owned),
            hold: held,
            comment: lead,
            changed: false,
        });
    }
    let waiting: HashSet<&str> = open
        .iter()
        .filter(|(_, value)| value["phase"] == "waiting")
        .map(|(task, _)| task.as_str())
        .collect();
    for (task, _) in open {
        if !covered.contains(task) && waiting.contains(task.as_str()) {
            check.items.push(CheckItem {
                task: task.clone(),
                state: "waiting".to_owned(),
                ..CheckItem::default()
            });
        }
    }
    check.unconfirmed = open
        .keys()
        .filter(|task| !covered.contains(*task) && !waiting.contains(task.as_str()))
        .count() as u64;
    check.recovered = sample["departures"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, d)| {
            d["goal"] == goal
                && d["state"] == "assessed"
                && d["assessment"]["verdict"] == "accept"
                && d["assessment"]["id"]
                    .as_str()
                    .is_some_and(|id| !id.trim().is_empty())
        })
        .count() as u64;
    check.state = if uncertain {
        "uncertain"
    } else if stale {
        "stale"
    } else if check.stalled > 0 {
        "stalled"
    } else if check.unconfirmed > 0 {
        "unconfirmed"
    } else if watching {
        "watching"
    } else if check.paused > 0 {
        "paused"
    } else if !waiting.is_empty() {
        "waiting"
    } else if check.recovered > 0 {
        "recovered"
    } else {
        "clear"
    };
    Ok(check)
}

fn matches(
    db: &Connection,
    threads: &[Thread],
    asked: (&[QuestionView], board::ReportWait),
    task: &crate::journal::types::Task,
    old: &Value,
    (work, facts): (&board::GoalWork, &observed::Facts),
    (sample_pause, sampled_landing): (Option<&Value>, Option<&Value>),
) -> Result<bool> {
    let now = observed::observation(task, work, threads, facts);
    if !observed::holds(old, &now, sampled_landing) {
        return Ok(false);
    }
    let Some(sample) = sample_pause else {
        return Ok(true);
    };
    let ready = task.state.phase == crate::journal::generated::Phase::Ready;
    let report = if task.state.phase == crate::journal::generated::Phase::Reported {
        task.latest_report.as_deref().unwrap_or_default()
    } else {
        ""
    };
    let current =
        premortem::pause(db, threads, asked, &task.id, report, ready)?.unwrap_or(Value::Null);
    Ok(*sample == current)
}

pub fn read(
    db: &Connection,
    journal: &Journal,
    goals: &mut [board::HomeGoal],
    (threads, questions): (&[Thread], &[QuestionView]),
    starts: HashMap<String, board::StartHold>,
    (standing, installed): (&board::Landing, Option<&str>),
) -> Result<()> {
    let attempt = premortem::latest_attempt(db)?;
    let uncertain = dangling(db, premortem::DEVICE)? || matches!(attempt, Latest::Failed);
    let sample = match attempt {
        Latest::Sample(sample) if !uncertain => sample,
        _ => {
            for goal in goals {
                goal.check = Some(unobserved(None, uncertain));
            }
            return Ok(());
        }
    };
    let (work, facts) = observed::work(
        db,
        journal,
        (threads, questions),
        starts,
        (standing, installed),
    )?;
    let active: HashMap<&str, &crate::journal::types::Task> = journal
        .tasks
        .iter()
        .filter(|t| !crate::journal::generated::finished(t.state.phase))
        .map(|t| (t.id.as_str(), t))
        .collect();
    let works: HashMap<&str, &board::GoalWork> = work
        .iter()
        .flat_map(|g| g.work.iter().map(|w| (w.task.as_str(), w)))
        .collect();
    let mut sampled: HashMap<&str, &Value> = HashMap::new();
    for row in checks_then_reports(&sample) {
        if let Some(task) = row["task"].as_str() {
            sampled.entry(task).or_insert(row);
        }
    }
    for goal in goals {
        let mut check = read_goal(
            db,
            Some(&sample),
            &goal.mission,
            &journal.observed_at,
            false,
        )?;
        if let Some(open) = sample["goals"][&goal.mission]["open"].as_object() {
            let current: Vec<&crate::journal::types::Task> = active
                .values()
                .copied()
                .filter(|t| t.mission == goal.mission)
                .collect();
            let mut held = HashSet::new();
            for (id, old) in open {
                let Some(task) = active.get(id.as_str()).copied() else {
                    continue;
                };
                if task.mission != goal.mission {
                    continue;
                }
                let Some(work) = works.get(id.as_str()).copied() else {
                    continue;
                };
                let row = sampled.get(id.as_str());
                let pause = row.map(|r| r.get("pause").unwrap_or(&Value::Null));
                let landing = row.and_then(|r| r.get("landing"));
                if matches(
                    db,
                    threads,
                    (questions, standing.wait),
                    task,
                    old,
                    (work, &facts),
                    (pause, landing),
                )? {
                    held.insert(id.as_str());
                }
            }
            for item in &mut check.items {
                item.changed = !held.contains(item.task.as_str());
            }
            let matched = held.len() as u64;
            let current_open = current.len() as u64;
            if matched != current_open || matched != open.len() as u64 {
                check.changed_open = Some(current_open.saturating_sub(matched));
                if !matches!(check.state, "uncertain" | "stale") {
                    check.state = "changed";
                }
            }
        }
        goal.check = Some(check);
    }
    Ok(())
}

pub fn reading_tag(db: &Connection) -> Result<String> {
    let Ok(attempt) = premortem::latest_attempt(db) else {
        return Ok(String::new());
    };
    let Ok(sample) = premortem::latest(db) else {
        return Ok(String::new());
    };
    let at = sample.as_ref().and_then(|s| s["at"].as_str());
    let late = overdue(at, Some(time::OffsetDateTime::now_utc()));
    let uncertain =
        matches!(attempt, Latest::Failed) || dangling(db, premortem::DEVICE).unwrap_or(false);
    Ok(format!("{late}{uncertain}"))
}

#[cfg(test)]
#[path = "goal_check_tests.rs"]
mod tests;
