use super::{
    Result,
    decisions::{decisions_complete, decisions_for},
    generated::{self, Standing},
    reviews,
    types::{Basis, Proposal},
};
use crate::{
    journal::{generated::Phase, types::Task},
    threads,
};
use rusqlite::Connection;

pub(super) fn standing(progress: bool) -> Standing {
    if progress {
        Standing::Progress
    } else {
        Standing::Settled
    }
}

/// Previous adoption and message coverage have independent guards.
pub(super) fn current(
    db: &Connection,
    thread: &str,
    basis: Option<&Basis>,
    standing: Standing,
) -> Result<bool> {
    let Some(basis) = basis else {
        return Ok(false);
    };
    let observed = threads::basis(db, thread)?;
    Ok(current_at(
        threads::subject_task(db, thread)?.as_ref(),
        basis,
        standing,
        &observed,
    ))
}

pub(super) fn current_at(
    task: Option<&Task>,
    basis: &Basis,
    standing: Standing,
    observed: &Basis,
) -> bool {
    let accepted = match task {
        Some(task) => {
            generated::task_holds(
                standing,
                task.state.phase == Phase::Accepted,
                task.state.phase == Phase::Cancelled,
                basis.task.as_ref().is_some_and(|b| b.report.is_some()),
            ) && basis.task.as_ref().is_some_and(|b| {
                task.requirements().mission_revision == b.expected.mission_revision
            })
        }
        None => basis.task.is_none(),
    };
    accepted
        && observed.context_revision == basis.context_revision
        && observed.task == basis.task
        && observed.mission_revision == basis.mission_revision
}

pub(super) fn covered(db: &Connection, thread: &str, basis: Option<&Basis>) -> Result<bool> {
    Ok(match basis {
        Some(b) => threads::coverage(db, thread)? == b.coverage,
        None => false,
    })
}

pub(super) struct Adoption {
    pub basis: bool,
    pub covered: bool,
    pub previous: bool,
    pub reviewed: bool,
    pub decisions: bool,
}

impl Adoption {
    pub(super) fn read(
        db: &Connection,
        (thread, basis, progress): (&str, Option<&Basis>, bool),
        proposal: &Proposal,
    ) -> Result<Self> {
        Ok(Self {
            basis: current(db, thread, basis, standing(progress))?,
            covered: covered(db, thread, basis)?,
            previous: basis
                .is_some_and(|b| threads::head(db, thread).is_ok_and(|h| h == b.previous)),
            reviewed: reviews::ready(db, proposal)?,
            decisions: decisions_complete(&proposal.content, &decisions_for(db, thread)?),
        })
    }
}
