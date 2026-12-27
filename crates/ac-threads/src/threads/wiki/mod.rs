mod adoption;
mod decisions;
pub mod files;
pub mod generated;
mod publication;
mod records;
pub mod reviews;
pub mod types;
pub mod view;

use super::{
    self as threads, Result, authority,
    generated::Facts,
    types::{Capability, Command, Request, nonblank},
};
use crate::{
    journal::{self, generated::Phase},
    storage,
};
use adoption::{Adoption, covered, current};
pub use decisions::decisions_for;
use decisions::with_decisions_appendix;
pub use generated::RULES;
use generated::Standing;
pub use publication::{finish, reconcile};
pub use records::{load, published};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
pub use types::{Basis, Coverage, Critique, Disposition, Review, TaskBasis, Wiki};
use types::{Proposal, Publication};
pub use view::render;
pub use view::{download, markdown, markdown_grounds, project};

/// What a conclusion proposed on this thread now stands on: a task that is not yet accepted gives progress.
fn proposed_standing(db: &Connection, thread: &str) -> Result<Standing> {
    Ok(match threads::subject_task(db, thread)? {
        Some(task) => generated::standing_of(task.state.phase == Phase::Accepted),
        None => Standing::Settled,
    })
}
pub fn authority(db: &Connection, request: &Request, facts: &mut Facts) -> Result<()> {
    match &request.command {
        Command::Propose { thread, basis, .. } => {
            facts.basis = current(db, thread, Some(basis), proposed_standing(db, thread)?)?;
            facts.covered = covered(db, thread, Some(basis))?;
            facts.previous = threads::head(db, thread)? == basis.previous;
        }
        Command::Review {
            thread,
            proposal,
            review,
        } => {
            let p = load(db, proposal)?;
            facts.proposal = p.thread == *thread
                && p.digest == review.digest
                && p.basis.as_ref() == Some(&review.basis);
        }
        Command::Dispose { thread, review, .. } => {
            let record: types::RecordedReview = journal::store::load(
                db,
                "SELECT document FROM workspace_reviews WHERE id=?1",
                review,
            )?;
            let p = load(db, &record.proposal)?;
            facts.proposal = p.thread == *thread;
            facts.disposer = super::generated::disposer(facts.publish, p.actor == request.actor);
        }
        Command::Publish {
            thread,
            proposal,
            digest,
        } => {
            let p = load(db, proposal)?;
            facts.proposal = p.thread == *thread
                && p.digest == *digest
                && storage::digest(p.content.as_bytes()) == p.digest;
            let of = (thread.as_str(), p.basis.as_ref(), p.progress);
            let now = Adoption::read(db, of, &p)?;
            facts.basis = now.basis;
            facts.covered = now.covered;
            facts.previous = now.previous;
            facts.reviewed = now.reviewed;
            facts.decisions = now.decisions;
        }
        _ => (),
    }
    Ok(())
}
pub fn execute(db: &Connection, request: &Request, at: &str) -> Result<Value> {
    match &request.command {
        Command::Propose {
            thread,
            basis,
            title,
            markdown,
            critique,
        } => {
            nonblank(markdown, "Markdown conclusion")?;
            reviews::selection(critique)?;
            if title.trim() != title
                || title.is_empty()
                || title.len() > 160
                || title
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '/' | '\\'))
            {
                return Err("Wiki title must contain 1 to 160 bytes without surrounding whitespace, control characters or path separators".into());
            }
            let author_context = if request.actor == "commander" {
                "commander".into()
            } else {
                super::session_list::load_session(db, &request.actor)?.provider_session
            };
            let task = threads::subject_task(db, thread)?;
            let assessment = task.as_ref().and_then(|task| task.assessments.last());
            let progress = proposed_standing(db, thread)? == Standing::Progress;
            let metadata = json!({"thread":thread,"basis":basis,"proposal":request.key,"author":request.actor,"assessment":assessment,"standing":if progress {"progress"} else {"settled"}});
            let canonical_markdown =
                with_decisions_appendix(markdown, thread, &decisions_for(db, thread)?);
            let content = format!(
                "---\n{}\n---\n\n{canonical_markdown}",
                serde_json::to_string_pretty(&metadata)?
            );
            let proposal = Proposal {
                id: request.key.clone(),
                thread: thread.clone(),
                basis: Some(basis.clone()),
                critique: Some(critique.clone()),
                author_context,
                actor: request.actor.clone(),
                title: title.clone(),
                digest: storage::digest(content.as_bytes()),
                content,
                recorded_at: at.into(),
                progress,
            };
            db.execute(
                "INSERT INTO workspace_proposals(id,thread,document) VALUES (?1,?2,?3)",
                params![proposal.id, thread, serde_json::to_string(&proposal)?],
            )?;
            Ok(json!({"proposal":proposal.id,"digest":proposal.digest}))
        }
        Command::Review {
            proposal, review, ..
        } => reviews::record(db, request, &load(db, proposal)?, review, at),
        Command::Dispose {
            review,
            dispositions,
            ..
        } => reviews::dispose(db, request, review, dispositions, at),
        Command::Publish {
            thread, proposal, ..
        } => {
            let p = load(db, proposal)?;
            let authority = authority::find(
                db,
                &request.actor,
                Some(&threads::target(db, thread)?.key()),
                Capability::Publish,
            )?
            .ok_or("No publication authority")?;
            let publication = Publication {
                id: request.key.clone(),
                thread: thread.clone(),
                proposal: p.id.clone(),
                basis: p.basis,
                authority: Some(authority),
                title: p.title.clone(),
                path: format!("wiki/thread-{thread}/publication-{}/{}.md", p.id, p.title),
                digest: p.digest,
                publisher: request.actor.clone(),
                prepared_at: at.into(),
                progress: p.progress,
            };
            db.execute("INSERT INTO workspace_publications(id,thread,proposal,state,document) VALUES (?1,?2,?3,'pending',?4)",params![request.key,thread,proposal,serde_json::to_string(&publication)?])?;
            Ok(
                json!({"publication":publication.id,"path":publication.path,"digest":publication.digest}),
            )
        }
        _ => Err("A wiki operation is required".into()),
    }
}
