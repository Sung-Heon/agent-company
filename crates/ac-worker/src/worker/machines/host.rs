//! A peer with no session asks the controller, through one command bound to its host, to reserve
//! ready work, register the CLI it started, raise a trust dialog and finish. The main key never
//! leaves the controller; the peer receives one session key with work on one task.
use super::history;
use crate::worker::Result;
use crate::worker::holdings;
use crate::worker::ledger;
use crate::worker::machines::survey::Survey;
use crate::worker::rotation_generated as rules;
use crate::worker::seat;
use crate::{
    client, credentials, storage,
    worker::{reclaim, seat::LandingLoad, seat_settings, trust_alert, view::named, view::source},
};
use ac_agents::file_lock::FileLock;
use controller::Controller;
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path};

mod controller;
mod offers;
pub mod retire;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::worker) enum Request {
    Discover {
        survey: Survey,
        free_slots: usize,
    },
    Reserve {
        choice: Value,
        survey: Survey,
        repositories: Vec<String>,
        free_slots: usize,
    },
    Register {
        name: String,
        agent: String,
        provider_session: String,
    },
    Trust {
        name: String,
        agent: String,
        request: String,
    },
    Finish {
        name: String,
        gone: bool,
    },
}

impl Controller<'_> {
    fn register(
        &self,
        journal: &Connection,
        name: &str,
        agent: &str,
        provider: &str,
    ) -> Result<Value> {
        let db = ledger::write(self.root)?;
        let row = ledger::named_row(&db, name)?.filter(|r| r.state != "finished");
        let owned = row.as_ref().is_some_and(|r| r.host == self.host);
        // An old controller may already have answered B before A took
        // another revision. Hold the window rather than refusing (closing) it.
        if owned && row.as_ref().is_some_and(|r| r.state == "reserved") {
            for other in ledger::open(self.root)? {
                if other.host == self.host
                    && other.state == "registered"
                    && retire::occupies(journal, &other)?
                {
                    return Err("Another worker still occupies this peer".into());
                }
            }
        }
        let session = named(&self.view["sessions"], "id", &json!(name));
        let same =
            session.is_none_or(|s| s["engine"] == agent && s["provider_session"] == provider);
        let thread = row
            .as_ref()
            .and_then(|r| named(&self.view["threads"], "id", &json!(r.task)));
        // Only a complete registration replays; a partial one passes every gate again, so a
        // conversation main moved meanwhile is never taken back.
        let grant = named(&self.view["grants"], "id", &json!(format!("{name}-grant")));
        let cancelled = match &row {
            Some(row) if owned => retire::cancelled(journal, self.root, name, &row.task)?,
            _ => false,
        };
        if rules::peer_hold(
            owned,
            cancelled,
            grant.is_some_and(|g| !g["revoked_at"].is_null()),
        ) {
            return Err("The peer registration is retiring. Keep its window until it exits".into());
        }
        let registered = session.is_some()
            && grant.is_some_and(|g| g["revoked_at"].is_null())
            && thread.is_some_and(|t| t["session"] == json!(name));
        let skipped = self
            .settings
            .skipped_for(self.host)
            .iter()
            .any(|s| s == agent)
            || ac_agents::worker::worker(agent).is_none();
        let (Some(row), Some(thread)) = (row, thread) else {
            return Ok(
                json!({"act":"refused","name":name,"reason":"No open reservation of this host"}),
            );
        };
        let basis_same =
            owned && same && !registered && self.registration_current(journal, &row, thread)?;
        let act = rules::peer_register(
            owned && same,
            registered,
            self.settings.enabled,
            skipped,
            basis_same,
        );
        if act == rules::PeerRegister::Refuse {
            return Ok(json!({"act":"refused","name":name,
                "reason":"The start switch, the CLI skip list, the task or its route changed, or another host holds it"}));
        }
        // Each step the workspace already shows is skipped, so a retry never repeats one.
        if session.is_none() {
            self.administer(
                format!("{name}-register"),
                json!({"operation":"register","session":name,"engine":agent,"provider_session":provider,"label":format!("{name} on {}", self.host)}),
            )?;
        }
        if grant.is_none() {
            let scope = json!({"kind":"target","key":format!("task:{}", row.task)});
            self.administer(
                format!("{name}-grant"),
                json!({"operation":"grant","session":name,"scope":scope,"capabilities":["work"],"source":source(&self.view, &json!(row.task))?,"reason":format!("Started as a worker for this task on {}", self.host)}),
            )?;
        }
        if thread["session"] != json!(name) {
            let mut assign = json!({"operation":"assign","thread":thread["id"],"generation":row.generation,
                "expected":thread["basis"]["task"]["expected"],"session":name,"seat_ready":true,
                "reason":format!("Started as a worker for this task on {}", self.host)});
            if let Some(report) = row
                .expected
                .get("resume_report")
                .or_else(|| row.expected.get("attempt_basis"))
            {
                assign["resume_report"] = report.clone();
            }
            self.command(format!("{name}-assign"), assign)?;
        }
        history::save(
            self.root,
            name,
            &json!({"task":row.task,"agent":agent}),
            self.host,
        )?;
        db.execute(
            "UPDATE peer_starts SET state='registered', agent=?2 WHERE name=?1 AND state='reserved'",
            params![name, agent],
        )?;
        let key = credentials::key(self.root, Some(name))?;
        Ok(json!({"act":"registered","name":name,"task":row.task,"key":key}))
    }

    fn trust(&self, name: &str, agent: &str, request: &str) -> Result<Value> {
        let start = request.strip_prefix("acw-").unwrap_or_default();
        if ac_agents::worker::worker(agent).is_none()
            || start.is_empty()
            || !start.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("A trust request names a known CLI and the start identity".into());
        }
        let db = ledger::write(self.root)?;
        let row = ledger::named_row(&db, name)?
            .filter(|r| r.host == self.host && r.state == "reserved")
            .ok_or("No unregistered reservation of this host")?;
        let files = self.root.join("peer-trust").join(name);
        fs::create_dir_all(&files)?;
        let record = json!({"task":row.task,"agent":agent,"request":request});
        trust_alert::trust_question(self.endpoint, &self.key, name, &files, &record, &self.view)?;
        Ok(json!({"act":"asked","name":name}))
    }

    /// The order of a local release: conversations, grant, task, key, then the reservation.
    fn finish(&self, name: &str, gone: bool) -> Result<Value> {
        let db = ledger::write(self.root)?;
        let row = ledger::named_row(&db, name)?.ok_or("No such reservation")?;
        let owned = row.host == self.host;
        if owned && row.state == "finished" {
            return Ok(json!({"act":"finished","name":name}));
        }
        if !rules::peer_finish(owned, gone) {
            return Err("Only the reserving host finishes, and only after its pane is gone".into());
        }
        let mine = client::worker_rows(name, "");
        let view = client::json_call(self.endpoint, &self.key, &mine, None)?;
        reclaim::return_threads(self.endpoint, &self.key, name, &view)?;
        let grant = named(&self.view["grants"], "id", &json!(format!("{name}-grant")));
        if grant.is_some_and(|grant| grant["revoked_at"].is_null()) {
            self.administer(
                format!("{name}-revoke"),
                json!({"operation":"revoke","grant":format!("{name}-grant"),"reason":"The peer worker session ended"}),
            )?;
        }
        reclaim::return_to_ready(self.endpoint, &self.key, name, &json!(row.task))?;
        let path = credentials::path(self.root, Some(name))?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        let _ = fs::remove_dir_all(self.root.join("peer-trust").join(name));
        db.execute(
            "UPDATE peer_starts SET state='finished' WHERE name=?1",
            [name],
        )?;
        Ok(json!({"act":"finished","name":name}))
    }
}

/// Runs on the controller as the command a peer's SSH key is restricted to, with HOST fixed.
pub(in crate::worker) fn serve(
    root: &Path,
    endpoint: &str,
    host: &str,
    landing: LandingLoad,
    seat_view: seat::SeatView,
) -> Result<Value> {
    let reply = answer(root, endpoint, host, landing, seat_view);
    // Only a machine the controller's reading lists is kept, so a stray HOST leaves no row.
    if super::readings(root).1.contains_key(host) {
        let problem = reply.as_ref().err().map(|e| e.to_string());
        ledger::note(
            root,
            host,
            "request",
            problem.as_deref(),
            reply.as_ref().ok(),
        );
    }
    reply
}

fn answer(
    root: &Path,
    endpoint: &str,
    host: &str,
    landing: LandingLoad,
    seat_view: seat::SeatView,
) -> Result<Value> {
    // Never wait for a peer to send its request while holding the controller's seat lock.
    let request: Request = input()?;
    client::patrol();
    let _seat = FileLock::wait(fs::File::create(root.join("worker-seat.lock"))?)?;
    let _launch = holdings::serialize_launches(root)?;
    let db = storage::read_database(&root.join("journal.sqlite3"))?;
    let (main, key) = credentials::main_key(root)?.ok_or("No current main")?;
    // Only selection reads the narrow board. Registration and recovery need full authority records.
    let (route, nomination) = match &request {
        Request::Discover { .. } => (seat::STATE, None),
        Request::Reserve {
            choice,
            repositories,
            ..
        } => (
            seat::STATE,
            Some((
                choice,
                repositories.as_slice(),
                offers::journal_version(&db)?,
            )),
        ),
        _ => (client::WORKERS, None),
    };
    let controller = Controller {
        root,
        endpoint,
        host,
        view: client::json_call(endpoint, &key, route, None)?,
        settings: seat_settings::settings(&db)?,
        key,
        main,
        landing,
    };
    match &request {
        Request::Discover { survey, free_slots }
        | Request::Reserve {
            survey, free_slots, ..
        } => controller.reserve(&db, survey, nomination, *free_slots, seat_view),
        Request::Register {
            name,
            agent,
            provider_session,
        } => controller.register(&db, name, agent, provider_session),
        Request::Trust {
            name,
            agent,
            request,
        } => controller.trust(name, agent, request),
        Request::Finish { name, gone } => controller.finish(name, *gone),
    }
}

/// Reads one JSON request of at most one MiB from standard input.
fn input<T: serde::de::DeserializeOwned>() -> Result<T> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err("Peer request exceeds one MiB".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}
