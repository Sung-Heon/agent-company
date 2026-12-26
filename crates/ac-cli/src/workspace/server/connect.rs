use super::{Actor, ApiResult, App, Arc, Extension, Json, State, blocking, json};
use crate::{
    journal, storage,
    workspace::{
        Result, connection,
        delivery::overlord::{self, Pane},
        store, terminal, threads,
        types::{Command, Request, Session, Target},
    },
};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use std::{path::Path, sync::Mutex};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
pub(super) struct Conversation {
    thread: String,
}

#[derive(Deserialize)]
pub(super) struct Choice {
    key: String,
    thread: String,
    pane: String,
    provider_session: String,
}

fn generation_main_holds(db: &Connection, thread: &str) -> Result<u64> {
    let (generation, role): (i64, Option<String>) = db.query_row(
        "SELECT generation,route_role FROM workspace_threads WHERE id=?1",
        [thread],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if thread.starts_with(terminal::THREADS)
        || matches!(threads::target(db, thread)?, Target::Task { .. })
    {
        return Err("A task or main's own terminal conversation cannot take a terminal.".into());
    }
    if role.as_deref() != Some("main") {
        return Err("Another session already receives this conversation.".into());
    }
    Ok(u64::try_from(generation)?)
}

fn registered(db: &Connection, provider: &str) -> Result<Vec<Session>> {
    journal::store::query(
        db,
        "SELECT document FROM workspace_sessions
         WHERE json_extract(document,'$.provider_session')=?1 ORDER BY id",
        [provider],
    )
}

fn obstacle(db: &Connection, pane: &Pane, panes: &[Pane]) -> Result<Option<String>> {
    let agent = &pane.agent;
    let Some(provider) = pane.session_id.as_deref().filter(|_| !pane.state_approx) else {
        return Ok(Some(format!(
            "{agent} does not say for certain which session this window runs, so ac could type to the wrong one."
        )));
    };
    let running = panes
        .iter()
        .filter(|one| one.session_id.as_deref() == Some(provider));
    if running.count() > 1 {
        return Ok(Some("More than one window runs this session.".into()));
    }
    if !matches!(pane.delivery.as_deref(), Some("typed" | "prompt")) {
        return Ok(Some(format!("ac cannot type into {agent}.")));
    }
    if ac_agents::agent(agent).is_none() {
        return Ok(Some(format!("ac cannot read what {agent} answers.")));
    }
    let known = registered(db, provider)?;
    let [session] = known.as_slice() else {
        return Ok((!known.is_empty()).then(|| "This session is registered twice.".into()));
    };
    Ok(db
        .query_row(
            "SELECT CASE
                 WHEN EXISTS(SELECT 1 FROM workspace_commissions c, json_each(c.document,'$.sessions') s
                     WHERE c.revoked_at IS NULL AND s.value=?1) THEN 'This is main''s own session.'
                 WHEN EXISTS(SELECT 1 FROM workspace_grants WHERE session=?1 AND revoked_at IS NULL)
                     THEN 'This session is working under a grant from main.'
                 WHEN EXISTS(SELECT 1 FROM workspace_threads WHERE session=?1)
                     THEN 'This session already receives a conversation.' END",
            [&session.id],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

fn only_the_commander(actor: &str) -> Result<()> {
    (actor == "commander")
        .then_some(())
        .ok_or_else(|| "Only the commander connects a terminal.".into())
}

fn local_panes(app: &App) -> Result<Vec<Pane>> {
    let (base, _) = app
        .overlord
        .as_ref()
        .ok_or("The terminal server is not configured.")?;
    let mut panes = overlord::sessions(base)
        .map_err(|error| format!("Terminals were not read: {}", overlord::problem(&*error)))?;
    panes.retain(|pane| !pane.agent.is_empty() && pane.agent != "shell");
    Ok(panes)
}

fn folder(pane: &Pane) -> &str {
    Path::new(&pane.cwd)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("/")
}

pub(super) async fn choices(
    State(app): State<Arc<App>>,
    Extension(Actor(actor)): Extension<Actor>,
    super::Query(Conversation { thread }): super::Query<Conversation>,
) -> ApiResult {
    blocking(move || {
        only_the_commander(&actor)?;
        let panes = local_panes(&app)?;
        let db = storage::read_database(&app.root.join("journal.sqlite3"))?;
        generation_main_holds(&db, &thread)?;
        let rows = panes
            .iter()
            .map(|pane| {
                let said = pane.latest_request.as_deref().unwrap_or_default();
                Ok(
                    json!({"pane":pane.pane,"agent":pane.agent,"folder":folder(pane),
                    "said":said.chars().take(120).collect::<String>(),
                    "provider_session":pane.session_id,"obstacle":obstacle(&db, pane, &panes)?}),
                )
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({ "panes": rows }))
    })
    .await
}

pub(super) async fn connect(
    State(app): State<Arc<App>>,
    Extension(Actor(actor)): Extension<Actor>,
    Json(choice): Json<Choice>,
) -> ApiResult {
    blocking(move || {
        only_the_commander(&actor)?;
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let panes = local_panes(&app)?;
        let provider = choice.provider_session;
        let pane = panes
            .iter()
            .find(|one| one.pane == choice.pane && one.session_id.as_ref() == Some(&provider))
            .ok_or("That window no longer runs the session you chose.")?;
        let db = storage::read_database(&app.root.join("journal.sqlite3"))?;
        let generation = generation_main_holds(&db, &choice.thread)?;
        if let Some(obstacle) = obstacle(&db, pane, &panes)? {
            return Err(obstacle.into());
        }
        let apply = |step: &str, command: Command, origin| {
            let request = Request {
                key: format!("{step}-{}", choice.key),
                actor: actor.clone(),
                acting: None,
                command,
            };
            store::apply_from(&app.root, &request, "authenticated_workspace", origin)
        };
        let session = match registered(&db, &provider)?.pop() {
            Some(session) => session.id,
            None => {
                let digest = storage::digest(provider.as_bytes());
                let id = format!("{}-{}", pane.agent, &digest[..16]);
                let command = Command::Register {
                    session: id.clone(),
                    engine: pane.agent.clone(),
                    provider_session: provider,
                    label: format!("{} in {}", pane.agent, folder(pane)),
                };
                apply("register", command, None)?;
                id
            }
        };
        let command = Command::Assign {
            thread: choice.thread,
            generation,
            expected: None,
            session: Some(session),
            reason: "The commander connected this terminal session.".into(),
            resume_report: None,
            resume_trigger: None,
            seat_ready: None,
        };
        let receipt = apply("connect", command, Some(connection::ORIGIN))?;
        let local = format!("http://{}/agent-company", app.address);
        super::refresh_markers(&app.root, &local, super::Mark::Refresh)?;
        Ok(receipt)
    })
    .await
}
