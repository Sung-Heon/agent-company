use super::{history, snapshot, task_view};
use crate::journal;
use crate::workspace::{
    Result, authority, board, conversation, delivery, landing, lifecycle, officer, promises, relay,
    repositories, threads, types::*, wiki, wip, worker,
};
use serde_json::{Value, json};
use std::path::Path;

pub(in crate::workspace) fn read(root: &Path, actor: &str, id: &str, tool: &str) -> Result<Value> {
    snapshot::read(root, |tx| {
        let viewer = Some(actor);
        let every = threads::read(tx, |_, _| Ok(()))?;
        let Some(thread) = every.iter().find(|t| t.id == id) else {
            return Ok(json!({"status":{"thread":null}}));
        };
        let basis = threads::basis(tx, id)?;
        let thread = Thread {
            context: ConversationBasis {
                coverage: basis.coverage.clone(),
                basis,
            },
            id: thread.id.clone(),
            target: thread.target.clone(),
            revision: thread.revision,
            generation: thread.generation,
            session: thread.session.clone(),
            route_role: thread.route_role.clone(),
            hold_seconds: thread.hold_seconds,
        };
        let selected = std::slice::from_ref(&thread);
        let mut comments = super::read_comments(tx, selected)?;
        let said = task_view::facts(&comments);
        task_view::drop_controller_notices(viewer, &mut comments, &said);
        let frames: Vec<Frame> = journal::store::query(
            tx,
            "SELECT document FROM workspace_frames WHERE thread=?1 ORDER BY sequence",
            [id],
        )?;
        let wiki = wiki::project(tx, root, selected)?;
        board::mark(&mut comments, &frames, &wiki, None, None);
        if matches!(tool, "evidence" | "decisions") {
            history::acknowledgements(tx, &mut comments)?;
            let mut state = json!({"actor":actor,"threads":[{"id":id}],"comments":comments});
            if tool == "evidence" {
                state["message_outcomes"] = json!(promises::outcomes(tx, selected)?);
            } else {
                state["questions"] = json!(conversation::questions(tx, selected, viewer)?);
            }
            return Ok(state);
        }
        let journal = history::journal_current(tx, root)?;
        let mains = lifecycle::Mains::read(tx)?;
        let questions = conversation::questions(tx, &every, viewer)?;
        let mut goals = board::goals(
            &journal,
            &every,
            &questions,
            repositories::placement::current(tx)?,
            worker::holdings::starts(root, &journal),
            &mains,
        );
        let wip = wip::view(tx, goals.iter().filter(|g| !g.closed).count() as u64)?;
        let ready = journal
            .tasks
            .iter()
            .filter(|task| task.state.phase == journal::generated::Phase::Ready)
            .count();
        let mut board = vec![format!(
            "viewer {actor} · {} open goals · limit {} · {ready} ready tasks",
            wip.open_goals, wip.max_open_goals
        )];
        let open: Vec<_> = goals
            .iter()
            .filter(|g| !g.closed)
            .map(|g| {
                board.push(format!(
                    "{} · {} · {} tasks{}",
                    g.mission,
                    g.title,
                    g.work.len(),
                    if g.awaiting_outcome {
                        " · awaiting goal outcome"
                    } else {
                        ""
                    }
                ));
                let mut row =
                    json!({"mission":g.mission,"title":g.title,"repository":g.repository});
                if g.awaiting_outcome {
                    row["awaiting_outcome"] = json!(true);
                }
                row
            })
            .collect();
        let recent: Vec<_> = comments
            .iter()
            .rev()
            .filter(|c| c.actor == actor)
            .filter_map(|c| {
                let proposal = relay::goal_proposal(id, &c.id, &c.body)?;
                Some(json!({"id":c.id,"recorded_at":c.recorded_at,"title":proposal["title"]}))
            })
            .take(5)
            .collect();
        let interpretations: Vec<Value> = journal::store::query(
            tx,
            "SELECT document FROM workspace_interpretations WHERE json_extract(document,'$.thread')=?1 ORDER BY sequence",
            [id],
        )?;
        let reviewers = task_view::reviewers(
            &authority::grants(tx)?,
            &lifecycle::all(tx)?,
            &journal,
            &mains,
        );
        let (_, installed) = crate::workspace::perf::projection(root);
        let standing = landing::board::standing(tx, &journal)?;
        board::pulse(
            (&standing, installed.as_ref().map(|i| i.rev.as_str())),
            (&questions, &questions),
            &mut goals,
            &every,
            &journal,
            tx,
            &reviewers,
        )?;
        let only = [id.to_owned()].into();
        let within = delivery::Within {
            threads: &only,
            history: true,
        };
        let pending = delivery::pending_for(
            tx,
            None,
            (&every, &landing::notice::notices()),
            Some(within),
            delivery::View::Count,
        )?;
        let known = (every.as_slice(), questions.as_slice());
        stopped(
            tx,
            &mut goals,
            known,
            &journal,
            (&interpretations, &standing),
        )?;

        let threads = board::threads(
            tx,
            selected.to_vec(),
            &board::Sources {
                actor: viewer,
                reviewers: &reviewers,
                goals: &goals,
                journal: &journal,
                frames: &frames,
                interpretations: &interpretations,
                questions: &questions,
                wiki: &wiki,
                pending: &pending,
                said: &said,
            },
        )?;
        let main = lifecycle::main_session(tx)?;
        let mut officer = json!(officer::project(tx, &journal, main.as_deref())?);
        officer::narrow(&mut officer, id);
        Ok(json!({"status":{
            "officer":officer,
            "thread":threads.first(), "frames":frames, "interpretations":interpretations,
            "viewer":actor, "board":board, "wip":wip, "open_goals":open,
            "recent_proposals":recent
        }}))
    })
}

fn stopped<C>(
    tx: &rusqlite::Connection,
    goals: &mut [board::Goal],
    (every, asked): (&[Thread<C>], &[QuestionView]),
    journal: &journal::types::Journal,
    (interpretations, landing): (&[Value], &board::Landing),
) -> Result<()> {
    let made = |task: &str| {
        let mut records = interpretations.iter();
        records.any(|i| i["kind"] == "work" && i["object"] == task)
    };
    let tasks = journal.tasks.iter().filter(|t| made(&t.id));
    let owners: std::collections::BTreeSet<_> = tasks
        .filter_map(|t| {
            let current = t.current_sortie.as_ref()?;
            let sortie = t.sorties.iter().find(|s| &s.id == current)?;
            Some(sortie.owner.as_str())
        })
        .collect();
    let delivery = delivery::stopped_refreshed(tx, &owners, every)?;
    let works = goals.iter_mut().flat_map(|g| &mut g.work);
    let works = works.filter(|w| made(&w.task));
    board::stops(tx, works, every, journal, asked, (&delivery, landing))
}
