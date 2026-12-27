use super::{Recent, ScreenProgress, history};
use crate::{
    journal::Journal,
    workspace::{
        board, brief, delivery, drafts, duty, idle_offer, lifecycle, links, perf, repositories,
        retro::Retro, schedule, types::*, wiki, wip::Wip, worker,
    },
};
use serde_json::Value;

#[derive(serde::Serialize)]
pub struct View {
    #[serde(skip)]
    pub screen_progress: Option<ScreenProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(flatten)]
    pub history: Option<history::History>,
    pub schema: &'static str,
    pub actor: Option<String>,
    pub journal: Journal,
    pub sessions: Vec<lifecycle::NamedSession>,
    pub grants: Vec<GrantView>,
    pub commissions: Vec<CommissionView>,
    pub frames: Vec<Frame>,
    pub questions: Vec<QuestionView>,
    /// The questions waiting for the viewer's decision, longest waiting first.
    pub decisions: Vec<board::Decision>,
    pub waiting: Vec<board::Wait>,
    pub interpretations: Vec<Value>,
    pub threads: Vec<board::ThreadView>,
    pub goals: Vec<board::Goal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent: Option<Recent>,
    /// The whiteboards of level 0 and which conversation is on which.
    pub boards: board::Boards,
    /// Every main address, listed from what exists.
    pub links: Vec<links::Link>,
    /// The repositories of the company and what this host reads of each checkout.
    pub repositories: Vec<repositories::Shown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<worker::next::NextWork>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncovered: Option<worker::next::Uncovered>,
    pub schedules: Vec<schedule::ScheduleView>,
    pub comments: Vec<Comment>,
    pub wiki: wiki::Wiki,
    pub delivery: delivery::Projection,
    /// What the viewer wrote and has not sent; nobody else is shown it.
    pub drafts: Vec<drafts::Draft>,
    pub conditions: Vec<Condition>,
    /// Latest committed observe by this viewer, even if every subject was retracted.
    pub own_report_sequence: Option<u64>,
    pub occurrences: duty::Count,
    /// Where an occurrence without an owner, and a reporter's outage, are raised.
    pub main_conversation: Option<String>,
    /// The open-goal WIP limit and the current open count.
    pub wip: Wip,
    /// The bounded facts the commander's home shows and `look` reads from the same object.
    pub home: board::Home,
    /// Idle workers offered independent work, held work with grounds, and idle time.
    pub idle_offer: idle_offer::IdleOffer,
    pub selection: Vec<Value>,
    /// The daily retro schedule and the latest retro on the board.
    pub retro: Retro,
    pub seat: worker::machines::SeatStatus,
    /// The returning main's one-place briefing: valid, superseded and uncertain
    /// commander instructions, with open work, promises and waiting reports.
    pub main_brief: brief::Brief,
    /// The registered notification device count, or unknown when the device
    /// store is unreadable. A read never creates the file.
    pub push_devices: Option<u32>,
    pub push_decisions: Option<u32>,
    pub push_delivery: Option<Value>,
    /// Installed state-build timing (one metric, live board only).
    pub perf: perf::Perf,
    /// The installed build, stated apart from acceptance.
    pub installed: Option<perf::Installed>,
}
