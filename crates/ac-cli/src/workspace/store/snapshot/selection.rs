use crate::workspace::store::Screen;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::workspace) enum Phase {
    Open,
    Inputs,
    Journal,
    Conversations,
    Wiki,
    Board,
    History,
    Delivery,
    Finish,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::workspace) enum SnapshotKind {
    Full,
    First,
    Look,
}

pub(in crate::workspace) struct Selection<'a> {
    pub session: Option<&'a str>,
    pub viewer: Option<&'a str>,
    pub task: Option<&'a str>,
    pub kind: SnapshotKind,
    pub screen: Option<Screen<'a>>,
    pub detail: bool,
}
