use super::super::{Actor, App, Value, first, headers::text, json, reading, store, views};
use crate::workspace::{delivery, store::WorkerRows};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, Default)]
pub(in crate::workspace::server) struct Selection {
    pub(in crate::workspace::server) session: Option<String>,
    pub(in crate::workspace::server) seat: Option<bool>,
    pub(in crate::workspace::server) workers: Option<bool>,
    pub(in crate::workspace::server) wake: Option<bool>,
    #[serde(flatten)]
    pub(in crate::workspace::server) loops: Loops,
    pub(in crate::workspace::server) omit: Option<String>,
    pub(in crate::workspace::server) select: Option<bool>,
    pub(in crate::workspace::server) task: Option<String>,
    pub(in crate::workspace::server) status: Option<String>,
    pub(in crate::workspace::server) read: Option<String>,
}

#[cfg(test)]
impl Selection {
    pub(in crate::workspace::server) fn of(session: Option<&str>) -> Self {
        Self {
            session: session.map(Into::into),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(in crate::workspace::server) struct ScreenHeaders {
    pub(in crate::workspace::server) refresh: bool,
    pub(in crate::workspace::server) selected: Option<String>,
    pub after: Option<i64>,
    pub amended_after: Option<u64>,
    pub scope: Option<String>,
    pub opening: bool,
    pub brief: bool,
}

impl ScreenHeaders {
    pub(super) fn read(headers: &axum::http::HeaderMap) -> Self {
        let text = |name| text(headers, name);
        Self {
            refresh: text("ac-refresh") == Some("1"),
            selected: text("ac-thread").map(str::to_owned),
            after: text("ac-after").and_then(|value| value.parse().ok()),
            amended_after: text("ac-after-amendment").and_then(|value| value.parse().ok()),
            scope: text("ac-scope")
                .filter(|scope| !scope.is_empty() && scope.len() <= 512)
                .map(str::to_owned),
            opening: text("ac-scope").is_some()
                && text("ac-base").is_none_or(|base| base == "none"),
            brief: text("ac-wait") == Some("bounded"),
        }
    }

    #[cfg(test)]
    pub(in crate::workspace::server) fn of(
        refresh: bool,
        selected: Option<String>,
        scope: Option<String>,
    ) -> Self {
        Self {
            refresh,
            selected,
            scope,
            ..Default::default()
        }
    }

    pub(in crate::workspace::server) fn key(&self) -> String {
        format!(
            "{:?}{:?}{:?}{:?}{}",
            self.scope, self.selected, self.after, self.amended_after, self.opening
        )
    }
}

#[derive(Clone, Copy)]
pub(in crate::workspace::server) enum Under<'a> {
    Alone,
    Turn(#[allow(dead_code)] &'a views::Turn),
}

pub(in crate::workspace::server) fn build(
    app: &App,
    actor: &Actor,
    selection: &Selection,
    kind: &str,
    known: Option<&str>,
    screen: &ScreenHeaders,
    under: Under<'_>,
) -> crate::workspace::Result<(String, Option<Value>)> {
    if matches!(kind, "first" | "board") && !matches!(under, Under::Turn(_)) {
        return Err("a board is built only in its turn".into());
    }
    let board = kind != "full";
    let omit = selection.omit.clone();
    let ScreenHeaders {
        refresh: screen_refresh,
        selected,
        after,
        amended_after,
        scope,
        opening,
        brief: _,
    } = screen.clone();
    if let Some((base, _)) = &app.overlord
        && app.host.get().is_none()
        && let Ok(host) = delivery::host(base)
    {
        let _ = app.host.set(host);
    }
    let overlord = app.overlord.as_ref().zip(app.host.get());
    let link = |view: &mut Value| {
        if let Some(((_, page), host)) = overlord {
            view["files"] = json!(format!("{page}/f/{host}"));
            view["overlord"] = json!(page);
        }
    };
    let session = if selection.task.is_some() {
        Some(actor.0.as_str())
    } else {
        selection.session.as_deref()
    };
    let view = format!(
        "{:?}{}{session:?}{overlord:?}{kind}{:?}{omit:?}{}{:?}{after:?}{amended_after:?}{scope:?}{opening}",
        app.started,
        actor.0,
        (&selection.task, &selection.status),
        if screen_refresh { "screen" } else { "" },
        selected
    );
    let use_screen = screen_refresh
        && kind == "board"
        && selection.task.is_none()
        && selection.session.is_none()
        && omit.is_none();
    let selected_view = store::Selection {
        session,
        viewer: Some(&actor.0),
        task: selection.task.as_deref(),
        detail: kind == "full" && selection.task.is_none(),
        kind: match kind {
            "first" => store::SnapshotKind::First,
            "look" => store::SnapshotKind::Look,
            _ => store::SnapshotKind::Full,
        },
        screen: use_screen.then_some(store::Screen {
            scope: scope.as_deref(),
            opening,
            selected: selected.as_deref(),
            after,
            amended_after,
        }),
    };
    let same = |tag: &str| views::holds(known, tag);
    let (tag, shown) =
        store::conditional_snapshot(&app.root, selected_view, &view, app.revision(), same)?;
    let Some(mut shown) = shown else {
        return Ok((tag, None));
    };
    if kind == "board" {
        shown.selection.clear();
    }
    if board {
        for pending in &mut shown.delivery.pending {
            pending.messages.clear();
        }
        for waiting in &mut shown.main_brief.waiting_delivery {
            if let Some(row) = waiting.as_object_mut() {
                row.remove("messages");
            }
        }
    }
    if use_screen {
        let labels = shown.screen_progress.as_mut().map(|row| row.labels.take());
        let mut value = store::screen_value(shown, selected.as_deref(), scope.is_some())?;
        if let Some(scope) = scope.as_deref() {
            store::scope_value(
                &mut value,
                scope,
                selected.as_deref(),
                labels.unwrap_or_default(),
            );
        }
        link(&mut value);
        value["read_publications"] = json!(reading::list(&app.root, &actor.0)?);
        return Ok((tag, Some(value)));
    }
    let first = kind == "first";
    if kind == "look" {
        let mut home = serde_json::to_value(&shown.home)?;
        for promise in home["promises"].as_array_mut().into_iter().flatten() {
            if let Some(row) = promise.as_object_mut() {
                row.remove("body");
            }
        }
        let view = json!({
            "schema": shown.schema,
            "actor": &shown.actor,
            "questions": &shown.questions,
            "decisions": &shown.decisions,
            "waiting": &shown.waiting,
            "home": home,
            "goals": &shown.goals,
            "threads": &shown.threads,
            "journal": {"tasks": &shown.journal.tasks},
            "sessions": &shown.sessions,
            "conditions": &shown.conditions,
            "idle_offer": &shown.idle_offer,
            "next": &shown.next,
            "uncovered": &shown.uncovered,
            "selection": &shown.selection,
            "seat": &shown.seat,
            "main_brief": {
                "main_session": &shown.main_brief.main_session,
                "possible_answers": &shown.main_brief.possible_answers,
            },
            "owed_replies": shown.history.as_ref().map_or(&[][..], |history| &history.owed_replies),
            "push_devices": shown.push_devices,
            "push_decisions": shown.push_decisions,
            "push_delivery": &shown.push_delivery,
            "perf": &shown.perf,
            "installed": &shown.installed,
        });
        if let Some(id) = selection.status.clone() {
            let thread = shown.threads.iter().find(|row| row.thread.id == id);
            let frames: Vec<_> = shown.frames.iter().filter(|row| row.thread == id).collect();
            let interpretations: Vec<_> = shown
                .interpretations
                .iter()
                .filter(|row| row["thread"] == id)
                .collect();
            let board =
                crate::workspace::board::text::board_lines(&view, "ENDPOINT", "SESSION_CREDENTIAL");
            let mut officer = serde_json::to_value(&shown.main_brief.officer)?;
            crate::workspace::officer::narrow(&mut officer, &id);
            return Ok((
                tag,
                Some(json!({"status":{
                    "officer":officer,
                    "thread":thread,"frames":frames,"interpretations":interpretations,"board":board,"viewer":shown.actor
                }})),
            ));
        }
        return Ok((tag, Some(view)));
    }
    // Select titles and opening messages from the typed rows without allocating
    // JSON for every task report, revision body and comment in the workspace.
    let rows = first.then(|| {
        (
            std::mem::take(&mut shown.journal.tasks),
            std::mem::take(&mut shown.comments),
        )
    });
    // Avoid materializing the audit trail and cited transcripts as JSON for the board.
    let missions = board.then(|| {
        shown.journal.entries.clear();
        std::mem::take(&mut shown.journal.missions)
    });
    let mut view = serde_json::to_value(&shown)?;
    if kind == "board" {
        view["amendment_cursors"] = store::amendment_cursors(&shown.comments, None, 0);
        view["comment_cursors"] = store::comment_cursors(&shown.comments, None);
    }
    if let Some(missions) = missions {
        let journal = view["journal"].as_object_mut().ok_or("Missing journal")?;
        journal.remove("entries");
        journal.insert(
            "missions".into(),
            Value::Array(
                missions
                    .into_iter()
                    .map(|m| {
                        let revisions: Vec<_> = m
                            .revisions
                            .into_iter()
                            .map(|r| json!({"title":r.title}))
                            .collect();
                        json!({"id":m.id,"revisions":revisions})
                    })
                    .collect(),
            ),
        );
    }
    link(&mut view);
    if let Some((tasks, comments)) = rows {
        return Ok((tag, Some(first::project(&view, &tasks, &comments)?)));
    }
    view["read_publications"] = json!(reading::list(&app.root, &actor.0)?);
    if let Some(omit) = &omit {
        let object = view.as_object_mut().ok_or("Missing snapshot")?;
        for name in omit.split(',') {
            if object.remove(name).is_some() {
                object
                    .entry("omitted")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .ok_or("Missing omitted list")?
                    .push(json!(name));
            }
        }
    }
    Ok((tag, Some(view)))
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub(in crate::workspace::server) struct Loops {
    pub(in crate::workspace::server) rows: Option<String>,
    pub(super) worker: Option<String>,
    pub(super) work: Option<String>,
}

impl Loops {
    pub(super) fn asked(self) -> Option<WorkerRows> {
        match (self.rows.as_deref(), self.worker) {
            (Some("resume"), None) => Some(WorkerRows::Resume),
            (Some("readings"), None) => Some(WorkerRows::Readings),
            (None, Some(name)) => Some(WorkerRows::Worker {
                name,
                work: self.work.unwrap_or_default(),
            }),
            _ => None,
        }
    }
}
