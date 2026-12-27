//! The work made from a conversation, as the conversation's own readers see it: what each task
//! covers, who took it last and what came back last, without reading any message text.
use super::{Derived, GoalWork, Judged, Made, Returned, Take, generated};
use crate::journal::types::{Assessment, Journal, Report, Sortie, Task};
use serde_json::Value;
use std::collections::HashMap;

/// The `work` interpretations and the journal's tasks, read once per snapshot.
pub(crate) struct Index<'a> {
    pairs: Vec<(String, String)>,
    records: HashMap<(&'a str, &'a str), &'a Value>,
    tasks: HashMap<&'a str, &'a Task>,
}

impl<'a> Index<'a> {
    pub(crate) fn new(interpretations: &'a [Value], journal: &'a Journal) -> Self {
        let mut pairs = vec![];
        let mut records = HashMap::new();
        for record in interpretations.iter().filter(|i| i["kind"] == "work") {
            if let (Some(thread), Some(task)) =
                (record["thread"].as_str(), record["object"].as_str())
            {
                pairs.push((thread.to_owned(), task.to_owned()));
                records.insert((thread, task), record);
            }
        }
        let tasks = journal.tasks.iter().map(|t| (t.id.as_str(), t)).collect();
        Self {
            pairs,
            records,
            tasks,
        }
    }

    /// The tasks `work` made from `thread`, by Lean `named` over the `work` pairs alone. Lean
    /// `concerned` is not used: it widens to every task of a named mission, which would show a
    /// sibling task of the same goal that this conversation never produced.
    pub(crate) fn of(&self, thread: &str, goals: &HashMap<&String, &GoalWork>) -> Vec<Derived> {
        generated::named(thread, &None, &[], &self.pairs)
            .iter()
            .filter_map(|id| {
                let record = self.records.get(&(thread, id.as_str()))?;
                let task = self.tasks.get(id.as_str())?;
                // Every task has a row under its goal: goals are built from every mission's tasks
                // before any narrowing, so this drops nothing a reader could otherwise see.
                Some(entry(task, goals.get(&task.id)?, record))
            })
            .collect()
    }
}

fn entry(task: &Task, row: &GoalWork, record: &Value) -> Derived {
    let text = |key: &str| record[key].as_str().map(str::to_owned);
    Derived {
        task: task.id.clone(),
        title: row.title.clone(),
        revision: task.state.revision,
        interpretation: Made {
            id: text("id").unwrap_or_default(),
            by: text("actor"),
            at: text("recorded_at"),
            read_up_to: record["basis"]["coverage"].clone(),
        },
        phase: row.phase,
        label: row.label.clone(),
        standing: row.standing.clone(),
        since: row.since.clone(),
        why: row.why.clone(),
        accepted: row.accepted.clone(),
        take: task.sorties.last().map(|s| take(task, s)),
        result: task.reports.last().map(|r| returned(task, r)),
    }
}

fn take(task: &Task, sortie: &Sortie) -> Take {
    Take {
        sortie: sortie.id.clone(),
        by: sortie.owner.clone(),
        at: sortie.recorded_at.clone(),
        revision: sortie.basis.revision,
        current: task.current_sortie.as_ref() == Some(&sortie.id),
    }
}

fn returned(task: &Task, report: &Report) -> Returned {
    let judged = |a: &Assessment| Judged {
        verdict: a.verdict,
        by: a.consumer.clone(),
        at: a.recorded_at.clone(),
    };
    Returned {
        report: report.id.clone(),
        sortie: report.sortie.clone(),
        by: report.actor.clone(),
        at: report.recorded_at.clone(),
        outcome: report.outcome,
        commit: report.commit.clone(),
        gate: report.gate.as_ref().map(|g| g.status),
        resume_when: report.resume_when.clone(),
        current: task.latest_report.as_ref() == Some(&report.id),
        verdict: task.assessment_for(report).map(judged),
    }
}
