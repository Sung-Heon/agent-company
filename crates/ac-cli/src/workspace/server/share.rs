use super::views::{self, Ready, Views};
use super::{Arc, Failure, broken};
use crate::workspace::store::WakeReads;
use std::{
    collections::HashMap,
    sync::{Mutex, Weak},
    time::Instant,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(super) type Answer = Arc<Ready>;

struct Built<T> {
    started: Instant,
    made: Result<T, Failure>,
}

type Turn<T> = tokio::sync::Mutex<Option<Built<T>>>;
pub(super) type Shared<R> = (Instant, Arc<tokio::sync::Mutex<R>>);

pub(super) struct Turns<T>(Mutex<HashMap<String, Weak<Turn<T>>>>);

impl<T: Clone + Send + 'static> Turns<T> {
    fn turn(&self, key: &str) -> Arc<Turn<T>> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, turn| turn.strong_count() > 0);
        if let Some(turn) = all.get(key).and_then(Weak::upgrade) {
            return turn;
        }
        let turn = Arc::new(Turn::new(None));
        all.insert(key.to_owned(), Arc::downgrade(&turn));
        turn
    }

    async fn read<B: Send + 'static>(
        &self,
        key: &str,
        arrived: Instant,
        ready: impl Future<Output = Result<(Permit, Instant, B), Failure>>,
        build: impl FnOnce(B) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let mut turn = self.turn(key).lock_owned().await;
        if let Some(built) = turn.as_ref().filter(|built| built.started >= arrived) {
            return built.made.clone();
        }
        let (permit, started, base) = ready.await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let made = build(base);
            *turn = Some(Built {
                started,
                made: made.clone(),
            });
            made
        })
        .await
        .map_err(broken)?
    }
}

struct Permit {
    _member: Option<OwnedSemaphorePermit>,
    _turn: views::Turn,
}

pub(super) struct Share {
    members: Arc<Semaphore>,
    views: Views,
    answers: Turns<Answer>,
    pub(super) wakes: Turns<Shared<WakeReads>>,
    pub(super) loops: Mutex<HashMap<String, (i64, Instant, Answer)>>,
}

impl Share {
    pub(super) fn beside(views: &Views) -> Self {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        Self::with_members((cpus / 8).clamp(1, views::MAX_BUILDS / 2), views.clone())
    }

    fn with_members(members: usize, views: Views) -> Self {
        Self {
            members: Arc::new(Semaphore::new(members)),
            views,
            answers: Turns(Mutex::default()),
            wakes: Turns(Mutex::default()),
            loops: Mutex::default(),
        }
    }

    async fn permit(&self, lead: bool) -> Result<Permit, Failure> {
        let member = match lead {
            true => None,
            false => Some(self.members.clone().acquire_owned().await.map_err(broken)?),
        };
        Ok(Permit {
            _member: member,
            _turn: self.views.turn("full").await,
        })
    }

    pub(super) async fn read(
        &self,
        key: &str,
        lead: bool,
        arrived: Instant,
        build: impl FnOnce() -> Result<Answer, Failure> + Send + 'static,
    ) -> Result<Answer, Failure> {
        let ready = async { Ok((self.permit(lead).await?, Instant::now(), ())) };
        self.answers.read(key, arrived, ready, |()| build()).await
    }

    pub(super) async fn read_over<R: Send + 'static>(
        &self,
        common: &Turns<Shared<R>>,
        (key, lead, arrived): (&str, bool, Instant),
        open: impl FnOnce() -> Result<R, Failure> + Send + 'static,
        build: impl FnOnce(&R) -> Result<Answer, Failure> + Send + 'static,
    ) -> Result<Answer, Failure> {
        let ready = async {
            let opening = async {
                let permit = self.permit(lead).await?;
                let started = Instant::now();
                Ok((permit, started, started))
            };
            let lane = if lead { "leads" } else { "members" };
            let common = common.read(lane, arrived, opening, |started| {
                Ok((started, Arc::new(tokio::sync::Mutex::new(open()?))))
            });
            let (started, reads) = common.await?;
            let reads = reads.lock_owned().await;
            Ok((self.permit(lead).await?, started, reads))
        };
        self.answers
            .read(key, arrived, ready, move |reads| build(&reads))
            .await
    }
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;
