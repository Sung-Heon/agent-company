// Generated from workspace/spec/Publication.lean.
pub const RULES: &str = "A conclusion proposed while its task is still running, waiting or reported stands in progress and one proposed after acceptance stands settled; the server derives which from the task's phase and nobody states it. A conclusion in progress holds for a task that is neither accepted nor cancelled, and a settled one for an accepted task with its delivered report. Both are current only while the whole conversation and every revision they were proposed on are unchanged, so a message sent afterwards makes the conclusion in progress outdated until a new one is proposed. A settled conclusion proposed after acceptance follows the one in progress as its previous adoption.\n\nPublication recovery rechecks the current target/task, previous adoption, exact conversation coverage, original authority and required independent review before writing or adopting the planned file. Missing facts, including legacy unknown coverage, cannot authorize adoption. A completed historical receipt is not a new pending effect.\n\n| Current basis | Same previous | Coverage current | Authority valid | Review ready | File | Decision |\n|---|---|---|---|---|---|---|\n| false | false | false | false | false | Missing | Superseded |\n| false | false | false | false | false | Matching | Superseded |\n| false | false | false | false | false | Different | Superseded |\n| false | false | false | false | true | Missing | Superseded |\n| false | false | false | false | true | Matching | Superseded |\n| false | false | false | false | true | Different | Superseded |\n| false | false | false | true | false | Missing | Superseded |\n| false | false | false | true | false | Matching | Superseded |\n| false | false | false | true | false | Different | Superseded |\n| false | false | false | true | true | Missing | Superseded |\n| false | false | false | true | true | Matching | Superseded |\n| false | false | false | true | true | Different | Superseded |\n| false | false | true | false | false | Missing | Superseded |\n| false | false | true | false | false | Matching | Superseded |\n| false | false | true | false | false | Different | Superseded |\n| false | false | true | false | true | Missing | Superseded |\n| false | false | true | false | true | Matching | Superseded |\n| false | false | true | false | true | Different | Superseded |\n| false | false | true | true | false | Missing | Superseded |\n| false | false | true | true | false | Matching | Superseded |\n| false | false | true | true | false | Different | Superseded |\n| false | false | true | true | true | Missing | Superseded |\n| false | false | true | true | true | Matching | Superseded |\n| false | false | true | true | true | Different | Superseded |\n| false | true | false | false | false | Missing | Superseded |\n| false | true | false | false | false | Matching | Superseded |\n| false | true | false | false | false | Different | Superseded |\n| false | true | false | false | true | Missing | Superseded |\n| false | true | false | false | true | Matching | Superseded |\n| false | true | false | false | true | Different | Superseded |\n| false | true | false | true | false | Missing | Superseded |\n| false | true | false | true | false | Matching | Superseded |\n| false | true | false | true | false | Different | Superseded |\n| false | true | false | true | true | Missing | Superseded |\n| false | true | false | true | true | Matching | Superseded |\n| false | true | false | true | true | Different | Superseded |\n| false | true | true | false | false | Missing | Superseded |\n| false | true | true | false | false | Matching | Superseded |\n| false | true | true | false | false | Different | Superseded |\n| false | true | true | false | true | Missing | Superseded |\n| false | true | true | false | true | Matching | Superseded |\n| false | true | true | false | true | Different | Superseded |\n| false | true | true | true | false | Missing | Superseded |\n| false | true | true | true | false | Matching | Superseded |\n| false | true | true | true | false | Different | Superseded |\n| false | true | true | true | true | Missing | Superseded |\n| false | true | true | true | true | Matching | Superseded |\n| false | true | true | true | true | Different | Superseded |\n| true | false | false | false | false | Missing | Superseded |\n| true | false | false | false | false | Matching | Superseded |\n| true | false | false | false | false | Different | Superseded |\n| true | false | false | false | true | Missing | Superseded |\n| true | false | false | false | true | Matching | Superseded |\n| true | false | false | false | true | Different | Superseded |\n| true | false | false | true | false | Missing | Superseded |\n| true | false | false | true | false | Matching | Superseded |\n| true | false | false | true | false | Different | Superseded |\n| true | false | false | true | true | Missing | Superseded |\n| true | false | false | true | true | Matching | Superseded |\n| true | false | false | true | true | Different | Superseded |\n| true | false | true | false | false | Missing | Superseded |\n| true | false | true | false | false | Matching | Superseded |\n| true | false | true | false | false | Different | Superseded |\n| true | false | true | false | true | Missing | Superseded |\n| true | false | true | false | true | Matching | Superseded |\n| true | false | true | false | true | Different | Superseded |\n| true | false | true | true | false | Missing | Superseded |\n| true | false | true | true | false | Matching | Superseded |\n| true | false | true | true | false | Different | Superseded |\n| true | false | true | true | true | Missing | Superseded |\n| true | false | true | true | true | Matching | Superseded |\n| true | false | true | true | true | Different | Superseded |\n| true | true | false | false | false | Missing | Superseded |\n| true | true | false | false | false | Matching | Superseded |\n| true | true | false | false | false | Different | Superseded |\n| true | true | false | false | true | Missing | Superseded |\n| true | true | false | false | true | Matching | Superseded |\n| true | true | false | false | true | Different | Superseded |\n| true | true | false | true | false | Missing | Superseded |\n| true | true | false | true | false | Matching | Superseded |\n| true | true | false | true | false | Different | Superseded |\n| true | true | false | true | true | Missing | Superseded |\n| true | true | false | true | true | Matching | Superseded |\n| true | true | false | true | true | Different | Superseded |\n| true | true | true | false | false | Missing | Superseded |\n| true | true | true | false | false | Matching | Superseded |\n| true | true | true | false | false | Different | Superseded |\n| true | true | true | false | true | Missing | Superseded |\n| true | true | true | false | true | Matching | Superseded |\n| true | true | true | false | true | Different | Superseded |\n| true | true | true | true | false | Missing | Superseded |\n| true | true | true | true | false | Matching | Superseded |\n| true | true | true | true | false | Different | Superseded |\n| true | true | true | true | true | Missing | Write |\n| true | true | true | true | true | Matching | Adopt |\n| true | true | true | true | true | Different | Conflict |\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum File {
    Missing,
    Matching,
    Different,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Write,
    Adopt,
    Conflict,
    Superseded,
}

#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn decide(current: bool, previous: bool, covered: bool, authorized: bool, reviewed: bool, file: File) -> Decision {
    if (((current && previous) && covered) && authorized) && reviewed {
        match file {
            File::Missing => Decision::Write,
            File::Matching => Decision::Adopt,
            File::Different => Decision::Conflict,
        }
    } else {
        Decision::Superseded
    }
}

/// Whether a conclusion stands on a task that has been accepted or on work still being carried out.
/// Only the server derives it, from the task's phase when the conclusion is proposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Settled,
    Progress,
}

#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn standing_of(accepted: bool) -> Standing {
    if accepted {
        Standing::Settled
    } else {
        Standing::Progress
    }
}

/// The task facts a conclusion's basis needs: a settled one an accepted task and its delivered
/// report, one in progress a task that is neither accepted nor cancelled.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn task_holds(standing: Standing, accepted: bool, cancelled: bool, reported: bool) -> bool {
    match standing {
        Standing::Settled => accepted && reported,
        Standing::Progress => !accepted && !cancelled,
    }
}

/// How an adopted conclusion reads: verified only while it is current, and otherwise by the first
/// thing that stands against it: its file, then its basis, then coverage that was never recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    Verified,
    Unverified(Option<File>),
    Outdated,
    Historical,
}

/// `file` is `none` when the file could not be observed; `covered` says the adoption recorded
/// the conversation it covered.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn reading(current: bool, file: Option<File>, covered: bool) -> Reading {
    if current {
        Reading::Verified
    } else if !(file == Some(File::Matching)) {
        Reading::Unverified(file)
    } else if covered {
        Reading::Outdated
    } else {
        Reading::Historical
    }
}

#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn file_word(x: File) -> String {
    match x {
        File::Missing => "missing".to_owned(),
        File::Matching => "matching".to_owned(),
        File::Different => "different".to_owned(),
    }
}

#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn reading_label(x: Reading) -> String {
    match x {
        Reading::Verified => "Current · verified".to_owned(),
        Reading::Unverified(a) => {
            [["File ".to_owned(), (match a {
                Some(f) => file_word(f),
                None => "unavailable".to_owned(),
            })].concat(), " · unverified".to_owned()].concat()
        }
        Reading::Outdated => "Outdated · input or evidence changed".to_owned(),
        Reading::Historical => "Historical · coverage unknown".to_owned(),
    }
}

/// What a conclusion in progress is read as before the label it would have once settled.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn standing_tag(x: Standing) -> String {
    match x {
        Standing::Settled => "".to_owned(),
        Standing::Progress => "In progress · ".to_owned(),
    }
}

/// The words an adopted conclusion is shown with.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn conclusion_label(standing: Standing, current: bool, file: Option<File>, covered: bool) -> String {
    [standing_tag(standing), reading_label(reading(current, file, covered))].concat()
}

/// A proposal is offered for adoption only on its current basis and with its required critique.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn proposal_label(standing: Standing, current: bool, ready: bool) -> String {
    [standing_tag(standing), (if !current {
        "Historical proposal".to_owned()
    } else if ready {
        "Ready for adoption".to_owned()
    } else {
        "Independent critique incomplete".to_owned()
    })].concat()
}

/// `required` is the number of independent critiques the proposal selected, if it recorded one.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn critique_label(required: Option<u64>, ready: bool) -> String {
    if required == Some(0) {
        "Independent critique not selected".to_owned()
    } else if ready {
        "Required critique recorded".to_owned()
    } else {
        "Required critique incomplete".to_owned()
    }
}

/// Whether a Decisions Made section is required: only when answered decisions exist. Rust reads
/// `hasAnswered` from the answered question·answer records on the thread.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn decisions_section_required(has_answered: bool) -> bool {
    has_answered
}

/// Whether the published page carries a complete Decisions Made section. Rust supplies both bools:
/// `sectionPresent` says the frozen content holds the heading, `allAnsweredListed` says every answered
/// question appears after it with its answer and source reference (containment is a heuristic, named as
/// such, not a proof of sense). The server injects the canonical section, so a stub cannot pass.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn decisions_ready(section_present: bool, all_answered_listed: bool) -> bool {
    section_present && all_answered_listed
}

/// Whether a completed conversation owes its conclusion wiki: completed and not published.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn wiki_outstanding(completed: bool, published: bool) -> bool {
    completed && !published
}

/// Whether a new proposal is needed: outstanding without a current proposal; this only hides the action.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn needs_new_proposal(outstanding: bool, proposed: bool) -> bool {
    outstanding && !proposed
}

/// The words an owed wiki is listed with.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn wiki_owed_label(owner: &str, proposed: bool) -> String {
    [["Wiki owed · owner: ".to_owned(), owner.to_owned()].concat(), (if proposed {
        " · proposal exists".to_owned()
    } else {
        " · proposal needed".to_owned()
    })].concat()
}

/// The review status one line on a report card shows for that report's own commit, computed by
/// the server from the reviews on the proposals of the task's conversations. A commitless report is
/// unknown. Any unresolved finding on any of those reviews, whatever head or plan it was delivered
/// on, is blocked, whatever else passed; so is a delivered block without findings at the report's
/// commit, which only a stored record from before such blocks were refused can be. Coverage counts only
/// reviews recorded with the report's exact commit, per proposal: fewer credited reviews than that
/// proposal's critique selection, or a selection of zero, is unknown, never a pass; the server reads
/// the card as covered when some proposal of the task meets its own selection, and shows the receipt
/// of that proposal's first credited review. A block delivered at the report's commit is shown as
/// overruled once all its findings are settled, by a fix without a new head or by a rejection, so a
/// disposition never turns a reviewer's block into a pass. The web client draws the
/// status and repeats no rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Unknown,
    Pass,
    Overruled,
    Blocked,
}

/// A delivered finding stays unresolved until it has a disposition, and a disposition that
/// promises a fix (Act Before Ship or Bundle Anyway) needs resolution evidence too.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn finding_unresolved(disposed: bool, promises_fix: bool, resolved: bool) -> bool {
    !disposed || (promises_fix && !resolved)
}

/// A review blocks when it delivered a block without naming a finding, or any of its findings is
/// unresolved.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn review_blocking(block_verdict: bool, findings_empty: bool, any_unresolved: bool) -> bool {
    (block_verdict && findings_empty) || any_unresolved
}

/// Credited reviews cover a commit when the proposal selected review at all and at least that
/// many distinct contexts and perspectives were credited at that commit.
#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn review_covered(needed: u64, credited: u64) -> bool {
    (0 < needed) && (needed <= credited)
}

#[rustfmt::skip]
#[allow(unused_parens, unused_variables, clippy::needless_borrow, clippy::deref_addrof, clippy::match_like_matches_macro, clippy::unnecessary_to_owned, clippy::redundant_slicing, clippy::useless_vec)]
pub fn review_status(has_commit: bool, blocked: bool, covered: bool, delivered_block: bool) -> ReviewStatus {
    if !has_commit {
        ReviewStatus::Unknown
    } else if blocked {
        ReviewStatus::Blocked
    } else if !covered {
        ReviewStatus::Unknown
    } else if delivered_block {
        ReviewStatus::Overruled
    } else {
        ReviewStatus::Pass
    }
}

#[cfg(test)]
#[rustfmt::skip]
impl crate::test_lean::Case for File {
    fn read(value: &serde_json::Value) -> Self {
        match value[0].as_str().unwrap() {
            "Missing" => Self::Missing,
            "Matching" => Self::Matching,
            "Different" => Self::Different,
            other => panic!("{other}"),
        }
    }
    fn show(&self) -> serde_json::Value {
        match self {
            Self::Missing => serde_json::json!(["Missing"]),
            Self::Matching => serde_json::json!(["Matching"]),
            Self::Different => serde_json::json!(["Different"]),
        }
    }
}

#[cfg(test)]
#[rustfmt::skip]
impl crate::test_lean::Case for Decision {
    fn read(value: &serde_json::Value) -> Self {
        match value[0].as_str().unwrap() {
            "Write" => Self::Write,
            "Adopt" => Self::Adopt,
            "Conflict" => Self::Conflict,
            "Superseded" => Self::Superseded,
            other => panic!("{other}"),
        }
    }
    fn show(&self) -> serde_json::Value {
        match self {
            Self::Write => serde_json::json!(["Write"]),
            Self::Adopt => serde_json::json!(["Adopt"]),
            Self::Conflict => serde_json::json!(["Conflict"]),
            Self::Superseded => serde_json::json!(["Superseded"]),
        }
    }
}

#[cfg(test)]
#[rustfmt::skip]
impl crate::test_lean::Case for Standing {
    fn read(value: &serde_json::Value) -> Self {
        match value[0].as_str().unwrap() {
            "Settled" => Self::Settled,
            "Progress" => Self::Progress,
            other => panic!("{other}"),
        }
    }
    fn show(&self) -> serde_json::Value {
        match self {
            Self::Settled => serde_json::json!(["Settled"]),
            Self::Progress => serde_json::json!(["Progress"]),
        }
    }
}

#[cfg(test)]
#[rustfmt::skip]
impl crate::test_lean::Case for Reading {
    fn read(value: &serde_json::Value) -> Self {
        match value[0].as_str().unwrap() {
            "Verified" => Self::Verified,
            "Unverified" => Self::Unverified(crate::test_lean::Case::read(&value[1])),
            "Outdated" => Self::Outdated,
            "Historical" => Self::Historical,
            other => panic!("{other}"),
        }
    }
    fn show(&self) -> serde_json::Value {
        match self {
            Self::Verified => serde_json::json!(["Verified"]),
            Self::Unverified(a0) => serde_json::json!(["Unverified", crate::test_lean::Case::show(a0)]),
            Self::Outdated => serde_json::json!(["Outdated"]),
            Self::Historical => serde_json::json!(["Historical"]),
        }
    }
}

#[cfg(test)]
#[rustfmt::skip]
impl crate::test_lean::Case for ReviewStatus {
    fn read(value: &serde_json::Value) -> Self {
        match value[0].as_str().unwrap() {
            "Unknown" => Self::Unknown,
            "Pass" => Self::Pass,
            "Overruled" => Self::Overruled,
            "Blocked" => Self::Blocked,
            other => panic!("{other}"),
        }
    }
    fn show(&self) -> serde_json::Value {
        match self {
            Self::Unknown => serde_json::json!(["Unknown"]),
            Self::Pass => serde_json::json!(["Pass"]),
            Self::Overruled => serde_json::json!(["Overruled"]),
            Self::Blocked => serde_json::json!(["Blocked"]),
        }
    }
}

#[cfg(test)]
#[rustfmt::skip]
pub fn rule(name: &str, args: &[serde_json::Value]) -> Option<serde_json::Value> {
    use crate::test_lean::Case;
    Some(match name {
        "decide" => decide(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2]), Case::read(&args[3]), Case::read(&args[4]), Case::read(&args[5])).show(),
        "standing_of" => standing_of(Case::read(&args[0])).show(),
        "task_holds" => task_holds(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2]), Case::read(&args[3])).show(),
        "reading" => reading(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2])).show(),
        "file_word" => file_word(Case::read(&args[0])).show(),
        "reading_label" => reading_label(Case::read(&args[0])).show(),
        "standing_tag" => standing_tag(Case::read(&args[0])).show(),
        "conclusion_label" => conclusion_label(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2]), Case::read(&args[3])).show(),
        "proposal_label" => proposal_label(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2])).show(),
        "critique_label" => critique_label(Case::read(&args[0]), Case::read(&args[1])).show(),
        "decisions_section_required" => decisions_section_required(Case::read(&args[0])).show(),
        "decisions_ready" => decisions_ready(Case::read(&args[0]), Case::read(&args[1])).show(),
        "wiki_outstanding" => wiki_outstanding(Case::read(&args[0]), Case::read(&args[1])).show(),
        "needs_new_proposal" => needs_new_proposal(Case::read(&args[0]), Case::read(&args[1])).show(),
        "wiki_owed_label" => wiki_owed_label(&<String>::read(&args[0]), Case::read(&args[1])).show(),
        "finding_unresolved" => finding_unresolved(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2])).show(),
        "review_blocking" => review_blocking(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2])).show(),
        "review_covered" => review_covered(Case::read(&args[0]), Case::read(&args[1])).show(),
        "review_status" => review_status(Case::read(&args[0]), Case::read(&args[1]), Case::read(&args[2]), Case::read(&args[3])).show(),
        _ => return None,
    })
}
