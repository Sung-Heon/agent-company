use super::{Boards, ThreadView};
use crate::board::{
    Result,
    comments::Screen,
    types::Thread,
    wiki::{
        self,
        types::*,
        view::{self, task_id},
    },
};
use crate::journal::{self, types::Task};
use rusqlite::Connection;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub fn preview(
    db: &Connection,
    root: &Path,
    journal: &journal::Journal,
    threads: &[Thread],
    selected: Option<&str>,
    only_published: bool,
) -> Result<Wiki> {
    let mut visible = HashMap::new();
    let works: HashMap<&str, &Task> = journal.tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut tasks: HashMap<&String, &Task> = HashMap::new();
    for thread in threads {
        if let Some(id) = task_id(thread) {
            tasks.insert(id, works.get(id.as_str()).copied().ok_or("Missing task")?);
        }
        let chosen = selected == Some(thread.id.as_str());
        visible.insert(thread.id.as_str(), (thread, chosen));
    }
    let published: HashSet<String> = db
        .prepare("SELECT proposal FROM workspace_publications")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let decisions = selected.map(|id| wiki::decisions_for(db, id));
    let decisions = decisions.transpose()?.unwrap_or_default();
    let mut proposals = vec![];
    for proposal in journal::store::query::<Proposal>(
        db,
        &format!(
            "SELECT document FROM workspace_proposals
             WHERE thread IN (SELECT value FROM json_each(?1)) {} ORDER BY sequence",
            match only_published {
                true => "AND id IN (SELECT proposal FROM workspace_publications)",
                false => "",
            }
        ),
        [serde_json::to_string(&visible.keys().collect::<Vec<_>>())?],
    )? {
        let Some(&(thread, chosen)) = visible.get(proposal.thread.as_str()) else {
            continue;
        };
        let task = view::task_for(&tasks, thread);
        let mut view = view::shown(thread, task, proposal, chosen.then(|| decisions.clone()))?;
        if published.contains(&view.proposal.id) {
            view::assess(db, &mut view, task)?;
        }
        proposals.push(view);
    }
    let publications = view::publications(db, root, &visible, &tasks, &proposals)?;
    let owed = view::owed(db, threads, &tasks, &proposals)?;
    Ok(Wiki {
        proposals,
        publications,
        owed,
        decisions_made: Vec::new(),
        report_reviews: Vec::new(),
    })
}

pub fn sent(
    thread: &str,
    done: bool,
    published: bool,
    selected: Option<&str>,
    board: Option<&[String]>,
) -> bool {
    selected == Some(thread)
        || (published || !done) && board.is_none_or(|board| board.iter().any(|id| id == thread))
}

pub fn settle(
    db: &Connection,
    journal: &journal::Journal,
    (visible, boards): (&[ThreadView], &Boards),
    screen: Screen<'_>,
    cards: &HashSet<&str>,
    wiki: &mut Wiki,
) -> Result<()> {
    let threads: HashMap<_, _> = visible.iter().map(|t| (t.thread.id.as_str(), t)).collect();
    let tasks: HashMap<_, _> = journal.tasks.iter().map(|t| (&t.id, t)).collect();
    let task_of = |thread: &str| task_id(&threads[thread].thread).map(|id| tasks[id]);
    let published = wiki.publications.iter().map(|p| &p.publication.proposal);
    let published: HashSet<&String> = published.collect();
    let selected = screen.selected;
    let board = screen.scope.map(|scope| {
        let board = boards.list.iter().find(|board| board.key == scope);
        board.map_or(&[][..], |board| &board.threads)
    });
    let kept = |view: &ProposalView| {
        let thread = view.proposal.thread.as_str();
        let done = threads[thread].done == Some(true);
        sent(
            thread,
            done,
            published.contains(&view.proposal.id),
            selected,
            board,
        )
    };
    for view in &mut wiki.proposals {
        let task = task_of(&view.proposal.thread);
        if !published.contains(&view.proposal.id)
            && (kept(view) || task.is_some_and(|task| cards.contains(task.id.as_str())))
        {
            view::assess(db, view, task)?;
        }
    }
    let mut left = cards.clone();
    for id in visible.iter().filter_map(|t| task_id(&t.thread)) {
        if !left.remove(id.as_str()) {
            continue;
        }
        let task = tasks[id];
        let of_task = |view: &&ProposalView| {
            task_id(&threads[view.proposal.thread.as_str()].thread) == Some(&task.id)
        };
        let proposals: Vec<_> = wiki
            .proposals
            .iter()
            .filter(of_task)
            .map(|p| (&p.proposal, p.reviews.as_slice()))
            .collect();
        wiki.report_reviews
            .extend(wiki::reviews::cards(task, &proposals));
    }
    wiki.proposals.retain(kept);
    for view in &mut wiki.proposals {
        if selected != Some(view.proposal.thread.as_str()) {
            view.reviews.clear();
        }
    }
    Ok(())
}
