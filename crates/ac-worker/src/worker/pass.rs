use super::{Result, client, credentials, pane, reclaim, slot_files, trust_alert, view};
use crate::{delivery::overlord, slots};
use serde_json::{Value, json};
use std::{fs, path::Path};

use super::generated::{Act, Facts};
use super::{
    slot_files::held,
    this_machine::base,
    view::{conversation, named, source},
};

/// The refusal of an agent whose composer overlord cannot read, such as OpenCode.
const UNREADABLE_COMPOSER: &str = "overlord: agent does not report whether its input is clear";

pub(super) fn pass(store: &Path, endpoint: &str, starter: &str, name: &str) -> Result<Value> {
    let (token, tree, files, record) = held(name)?;
    let (base, admin) = (base()?, store.join("administration.key"));
    let starter = Path::new(starter);
    let entered = fs::read_to_string(files.join("entered")).is_ok();
    let (status, marked, child) = slot_files::markers(&token, &files)?;
    let ours = |p: &&overlord::Pane| pane::recorded(&record, child.as_deref(), p);
    let here = |p: &&overlord::Pane| ours(p) && json!(p.cwd) == record["cwd"];
    let panes = overlord::sessions(&base)?;
    let mine = client::worker_rows(name, record["task"].as_str().unwrap_or_default());
    let view = client::json_call(endpoint, starter, &mine, None)?;
    let grant = named(&view["grants"], "id", &json!(format!("{name}-grant")));
    let task_id = &record["task"];
    let task = named(&view["journal"]["tasks"], "id", task_id);
    let did =
        |list: &str, key: &str| task.is_some_and(|t| named(&t[list], key, &json!(name)).is_some());
    let assigned = view["threads"].as_array().is_some_and(|threads| {
        threads.iter().any(|thread| {
            thread["session"] == json!(name)
                && thread["target"] == json!({"kind":"task","id":record["task"]})
        })
    });
    let active = task.and_then(|t| view::active(t, name));
    // Cleanup includes sibling discussions and revoked grants. Observations need the live primary route.
    let routed = grant.is_some_and(|g| g["revoked_at"].is_null())
        && named(&view["threads"], "id", &record["task"]).is_some_and(|t| t["session"] == name);
    let last = match active.filter(|_| routed).and_then(|t| t["id"].as_str()) {
        Some(sortie) => {
            let db = crate::storage::read_database(&store.join("journal.sqlite3"))?;
            crate::board::episode::Episode::last(
                &db,
                record["task"].as_str().unwrap_or_default(),
                sortie,
            )?
        }
        None => crate::board::episode::Episode::default(),
    };
    let pane = panes.iter().find(ours);
    let agent = pane.filter(|p| pane::agent(p));
    let certain = agent.and_then(|p| p.session_id.as_deref());
    let alive = agent.is_some();
    let dirty = !slots::uncommitted(&tree)?.is_empty();
    let facts = Facts {
        gone: pane.is_none(),
        matching: pane.as_ref().is_some_and(here),
        marked,
        registered: credentials::path(store, Some(name))?.exists() && grant.is_some(),
        certain: certain.is_some(),
        exited: status.is_some(),
        taken: did("sorties", "owner"),
        reported: active.is_none() && did("reports", "actor"),
        rested: agent.is_some_and(super::outcome::rested),
        dirty,
        assigned,
        alive,
    };
    let acting = fs::read_to_string(starter)?;
    let acting = acting.split_once(':').map(|(session, _)| session);
    // A take can commit while the state response or a pane lookup is in flight.
    // Check the recorded task before ordinary exit, close or release effects.
    let check_task = |action: &str| -> Result<()> {
        let db = crate::storage::read_database(&store.join("journal.sqlite3"))?;
        let current = super::machines::retire::task_document(
            &db,
            task_id.as_str().ok_or("Missing worker task")?,
        )?
        .ok_or("Missing worker task before cleanup")?;
        if task.is_none_or(|seen| {
            seen["state"] != json!(current.state)
                || seen["current_sortie"] != json!(current.current_sortie)
        }) {
            return Err(
                format!("The worker task changed before {action}. Keeping the slot.").into(),
            );
        }
        Ok(())
    };
    let standing = super::generated::stand(&facts);
    let worker_key = credentials::path(store, Some(name))?;
    let registered = named(&view["sessions"], "id", &json!(name))
        .filter(|s| s["engine"] == record["agent"])
        .and_then(|s| s["provider_session"].as_str());
    let pre_take = active.is_none()
        && task.is_some_and(|t| t["state"]["phase"] == "ready")
        && routed
        && facts.registered
        && !facts.taken
        && !facts.reported;
    let pre_limit = pre_take && facts.rested && super::outcome::free_limit(agent);
    let mut act = super::generated::standing_act(standing);
    let limit_note = if act == Act::Release {
        None
    } else {
        let notices = match active {
            Some(_) => super::outcome::limit_notices(
                &crate::storage::read_database(&store.join("journal.sqlite3"))?,
                task_id.as_str().unwrap_or_default(),
            )?,
            None => Value::Null,
        };
        super::outcome::Check {
            record: &record,
            agent,
            facts: &facts,
            assigned: routed,
            last: active.map(|_| last),
            registered,
            sortie: active.or(pre_take.then_some(&Value::Null)),
            comments: &notices,
            name,
            token: &token,
            files: &files,
            tree: &tree,
        }
        .sync(&base, endpoint, &worker_key)?
    };
    if pre_limit {
        act = Act::Look;
    }
    let mut says = super::limit_recovery::note_says(
        super::generated::standing_says(standing),
        standing,
        limit_note,
        pre_limit,
    );
    let send = |by: &Path, key: &str, acting: Option<&str>, command: Value| {
        let request = json!({"key":format!("{name}-{key}"),"acting":acting,"command":command});
        let proof = acting.map(|_| starter);
        client::acting_call(endpoint, by, proof, "commands", Some(&request))
    };
    let apply = |key: &str, command: Value| send(&admin, key, acting, command);
    let return_threads = || -> Result<()> {
        check_task("cleanup")?;
        reclaim::return_threads(endpoint, starter, name, &view)
    };
    let reporter = reclaim::Reporter {
        endpoint,
        key: starter,
        name,
        acting,
        view: &view,
        token: &token,
    };
    if super::generated::trust_alert(&facts, child.is_some(), true) {
        let agent = record["agent"].as_str().and_then(ac_agents::agent);
        let detected = record["pane"]
            .as_str()
            .and_then(|p| overlord::screen(&base, p).ok())
            .is_some_and(|screen| agent.is_some_and(|a| a.trust_prompt(&screen)));
        if super::generated::trust_alert(&facts, child.is_some(), detected) {
            trust_alert::trust_question(endpoint, starter, name, &files, &record, &view)?;
        }
    }
    if act != Act::Exit {
        reporter.exit_accepted(&files);
    }
    if standing == super::generated::Standing::LeftWork {
        let _ = reporter.ownerless(&tree);
    }
    let (id, mut typed) = (record["request"].as_str().unwrap_or_default(), Value::Null);
    match (act, record["pane"].as_str(), certain) {
        (Act::Register, _, Some(session)) => {
            let thread = conversation(&view, &record["task"], name)?;
            apply(
                "register",
                json!({"operation":"register","session":name,"engine":record["agent"],"provider_session":session,"label":name}),
            )?;
            let scope = json!({"kind":"target","key":format!("task:{}", record["task"].as_str().unwrap_or_default())});
            apply(
                "grant",
                json!({"operation":"grant","session":name,"scope":scope,"capabilities":["work"],"source":source(&view, &record["task"])?,"reason":"Started as a worker for this task"}),
            )?;
            if thread["session"] != json!(name) {
                let mut assign = json!({"operation":"assign","thread":thread["id"],"generation":thread["generation"],"expected":thread["basis"]["task"]["expected"],"session":name,"reason":"Started as a worker for this task", "resume_report":record["resume_report"], "resume_trigger":record["resume_trigger"]});
                // Only an explicit manual start or an exact restart may revise non-ready work.
                let legacy_restart = record.get("seat_start").is_none()
                    && record["resume_report"].is_string()
                    && record["resume_trigger"].is_string();
                if record["seat_start"].as_bool() != Some(false) && !legacy_restart {
                    assign["seat_ready"] = json!(true);
                }
                send(starter, "assign", None, assign)?;
            }
            if let Err(error) = super::machines::registered(store, &base, name, &record) {
                eprintln!("Could not record the worker machine for {name}: {error}");
            }
            credentials::key(store, Some(name))?;
        }
        (Act::Exit, Some(pane), _) => {
            check_task("exit")?;
            let agent = record["agent"].as_str().unwrap_or_default();
            let worker = ac_agents::worker::worker(agent).ok_or("AGENT is not a known agent")?;
            let session = named(&view["sessions"], "id", &json!(name));
            let session = session.and_then(|session| session["provider_session"].as_str());
            let reason = match (&status, session) {
                (None, Some(session)) => {
                    let refused = pane::request_exit(&base, worker, (pane, session), id)?;
                    typed = json!(refused.as_deref().unwrap_or(worker.exit));
                    // An agent that cannot report a clear composer is never asked to exit;
                    // its report or wait is recorded, so the pane is closed instead.
                    if refused.as_deref() == Some(UNREADABLE_COMPOSER) {
                        if !overlord::sessions(&base)?.iter().any(|p| here(&p)) {
                            return Err("The pane changed; nothing was closed".into());
                        }
                        overlord::close(&base, pane)?;
                        typed = json!("closed the pane");
                        None
                    } else {
                        refused
                    }
                }
                (None, None) => Some("exit not typed".to_owned()),
                _ => None,
            };
            match reason {
                None => {
                    reporter.exit_accepted(&files);
                    slot_files::write(&token, files.join("exit"), "")?;
                }
                Some(reason) => {
                    if let Some(summary) = reporter.exit_refused(&files, pane, &reason) {
                        act = Act::Look;
                        says = format!("Look: {summary}");
                    }
                }
            }
        }
        (Act::Close, Some(pane), _) => {
            if !overlord::sessions(&base)?.iter().any(|p| here(&p)) {
                return Err("The pane changed; nothing was closed".into());
            }
            return_threads()?;
            overlord::close(&base, pane)?;
        }
        (Act::Release, ..) => {
            let live =
                pane::live_in_slot(&base, record["cwd"].as_str().unwrap_or_default(), &tree)?;
            if let Some((pane_id, agent_name)) = live {
                act = Act::Look;
                says = format!("Look: {}", reporter.live_agent(&pane_id, &agent_name));
            } else {
                let sequence = || {
                    let mut db = crate::storage::read_database(&store.join("journal.sqlite3"))?;
                    reclaim::limit_sequence(&db.transaction()?, name)
                };
                let guard = super::limit_recovery::release_guard(
                    &files,
                    endpoint,
                    &worker_key,
                    name,
                    sequence,
                );
                if let Err(error) = &guard {
                    act = Act::Look;
                    says = format!(
                        "Look: worker {name} free-limit board reading could not be cleared; keeping the slot to retry. {error}"
                    );
                } else {
                    return_threads()?;
                    if grant.is_some_and(|grant| grant["revoked_at"].is_null()) {
                        apply(
                            "revoke",
                            json!({"operation":"revoke","grant":format!("{name}-grant"),"reason":"The worker session ended"}),
                        )?;
                    }
                    reporter.clear(&reclaim::SUFFIXES);
                    reclaim::return_to_ready(endpoint, starter, name, &record["task"])?;
                    if let Some(pane_id) = record["pane"].as_str()
                        && overlord::sessions(&base)?.iter().any(|p| here(&p))
                    {
                        overlord::close(&base, pane_id)?;
                    }
                    let _ = fs::remove_file(credentials::path(store, Some(name))?);
                    slots::release(&token, false)?;
                }
            }
        }
        _ => {}
    }
    Ok(
        json!({"task":record["task"],"pane":record["pane"],"entered":entered,"gone":facts.gone,"session":certain,"registered":facts.registered,"taken":facts.taken,"reported":facts.reported,"status":status,"typed":typed,"standing":standing,"act":act,"says":says}),
    )
}
