use super::effect::{Record, claimed_label, effect_label};
use crate::board::generated::Effect;
use crate::journal::Verdict;
use crate::journal::types::Task;

pub(crate) const ROW_LIMIT: usize = 384;
pub(crate) const ACCEPTED_SLICE: usize = 768;
const UNFINISHED_SLICE: usize = 384;
pub(crate) const BODY_BUDGET: usize = 2048;

fn prefix_bytes(value: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if out.len() + ch.len_utf8() > max {
            break;
        }
        out.push(ch);
    }
    out
}

fn cut_bytes(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_owned();
    }
    const ELLIPSIS: &str = "…";
    if max < ELLIPSIS.len() {
        return prefix_bytes(value, max);
    }
    format!("{}{ELLIPSIS}", prefix_bytes(value, max - ELLIPSIS.len()))
}

pub(crate) fn compact_accepted(effect: Effect, record: &Option<Record>, budget: usize) -> String {
    let label = record.as_ref().map_or_else(
        || effect_label(effect).to_owned(),
        |r| claimed_label(effect, r),
    );
    if budget <= label.len() {
        return prefix_bytes(&label, budget);
    }
    let Some(r) = record else {
        return label;
    };
    let prefix = format!("{label} · 근거 ");
    let fixed = prefix.len() + " (".len() + ")".len();
    if budget <= fixed {
        return label;
    }
    let rest = budget - fixed;
    let actor_budget = rest.min(48);
    let evidence_budget = rest - actor_budget;
    let actor = cut_bytes(&r.actor, actor_budget);
    let evidence = cut_bytes(&r.evidence, evidence_budget);
    format!("{prefix}{evidence} ({actor})")
}

pub(crate) fn compact_row(task: &str, title: &str, phase: &str) -> String {
    let prefix = format!("\n- {task} · ");
    let suffix = format!(" · {phase}");
    let room = ROW_LIMIT.saturating_sub(prefix.len() + suffix.len());
    format!("{prefix}{}{suffix}", cut_bytes(title, room))
}

pub(crate) fn compact_accepted_row(
    task: &str,
    title: &str,
    effect: Effect,
    record: &Option<Record>,
) -> String {
    let head = format!(
        "\n- {task} · {} · 과제 수락 · ",
        cut_bytes(title, ROW_LIMIT / 4)
    );
    let room = ROW_LIMIT.saturating_sub(head.len());
    format!("{head}{}", compact_accepted(effect, record, room))
}

pub(crate) fn full_row(
    task: &Task,
    title: &str,
    owner: &str,
    judge: &str,
    phase: &str,
    assessment: Option<&crate::journal::types::Assessment>,
) -> Option<String> {
    let mut line = format!(
        "\n- {} · {title:.48} · {phase} · 담당 {owner} · 비교 요청 {judge}",
        task.id
    );
    if let Some(r) = task.reports.last() {
        line.push_str(&format!(" · 마지막 보고 {} ({})", r.id, r.actor));
        if let Some(a) = assessment {
            let verdict = match a.verdict {
                Verdict::Accept => "수락",
                Verdict::Reject => "반려",
            };
            line.push_str(&format!(" · {verdict} {}", a.id));
        }
    } else {
        line.push_str(" · 보고 미확인");
    }
    (line.len() <= ROW_LIMIT).then_some(line)
}

#[derive(Default)]
pub(crate) struct Row {
    pub id: String,
    pub line: String,
    pub accepted_at: String,
    pub looks: i64,
    pub last_look: Option<String>,
    pub last_listed: Option<String>,
}

fn take_rows(rows: Vec<Row>, cap: usize, used: &mut usize) -> (Vec<Row>, Vec<Row>) {
    rows.into_iter().partition(|row| {
        let fits = *used + row.line.len() <= cap;
        *used += if fits { row.line.len() } else { 0 };
        fits
    })
}

pub(crate) fn within(budget: usize, [fresh, awaiting, unfinished]: [Vec<Row>; 3]) -> Vec<Row> {
    let slice = |rows: &[Row], most: usize| if rows.is_empty() { 0 } else { most };
    let awaiting_reserve = slice(&awaiting, budget.min(ACCEPTED_SLICE));
    let left = budget - awaiting_reserve;
    let accepted = budget - slice(&unfinished, left.min(UNFINISHED_SLICE));
    let mut used = 0;
    let mut parts = [
        (fresh, accepted - awaiting_reserve),
        (awaiting, accepted),
        (unfinished, budget),
    ]
    .map(|(rows, cap)| take_rows(rows, cap, &mut used));
    for (chosen, rest) in &mut parts {
        let (more, _) = take_rows(std::mem::take(rest), budget, &mut used);
        chosen.extend(more);
    }
    parts.into_iter().flat_map(|(chosen, _)| chosen).collect()
}
