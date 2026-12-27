use crate::workspace::{Result, delivery, landing::notice, types::*};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashSet;

pub(super) fn named<'a>(
    session: Option<&'a str>,
    visible: &'a [Thread],
    comments: &'a [Comment],
    interpretations: &'a [Value],
) -> HashSet<&'a str> {
    (visible.iter().filter_map(|t| t.session.as_deref()))
        .chain(comments.iter().map(|c| c.actor.as_str()))
        .chain(interpretations.iter().filter_map(|i| i["actor"].as_str()))
        .chain(session)
        .collect()
}

type Deliver = Box<dyn FnOnce(&Connection) -> Result<delivery::Projection>>;

pub(super) fn deliver(
    beside: Option<Connection>,
    every: Vec<Thread>,
    only: Option<(HashSet<String>, bool)>,
    owners: HashSet<String>,
    detail: bool,
) -> Deliver {
    let project = move |db: &Connection| {
        let only = only.as_ref().map(|(threads, history)| delivery::Only {
            threads,
            owners: &owners,
            history: *history,
        });
        delivery::project(db, None, &every, only, detail, &notice::notices())
            .map_err(|e| e.to_string())
    };
    let Some(db) = beside else {
        return Box::new(move |db| Ok(project(db)?));
    };
    let reading = std::thread::spawn(move || project(&db));
    Box::new(move |_| {
        Ok(reading
            .join()
            .map_err(|_| "The delivery reading failed")??)
    })
}
