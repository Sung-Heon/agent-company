use crate::workspace::store::Screen;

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
