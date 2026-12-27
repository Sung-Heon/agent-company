use super::{Connection, Result, Task};
use crate::board::generated::retro_action;
use crate::board::lifecycle::Mains;
use crate::journal::{Verdict, generated::Phase};
use std::collections::HashMap;

mod counts;
mod effect;
mod layout;
use effect::{AFTER_ACCEPTANCE_AND_LINK, RETROS_LISTING_TASK, effect_of, effects, shown};
use layout::{BODY_BUDGET, Row, compact_accepted_row, compact_row, full_row, within};

pub fn annotate(
    db: &Connection,
    journal: &crate::journal::types::Journal,
    goals: &mut [crate::board::Goal],
    mains: &Mains,
) -> Result<()> {
    let linked: std::collections::HashSet<String> = db
        .prepare(
            "SELECT json_extract(i.document,'$.object') FROM workspace_retros r
             JOIN workspace_interpretations i ON i.thread=r.thread
             WHERE json_extract(i.document,'$.kind')='work'",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let followed = |t: &&Task| t.state.phase == Phase::Accepted && linked.contains(&t.id);
    let followed: Vec<&Task> = journal.tasks.iter().filter(followed).collect();
    if followed.is_empty() {
        return Ok(());
    }
    let effects = effects(db)?;
    for task in followed {
        let Some((effect, record)) = effect_of(db, task, &effects, mains)? else {
            continue;
        };
        for work in goals.iter_mut().flat_map(|g| g.work.iter_mut()) {
            if work.task == task.id {
                work.standing = format!("{} · {}", work.standing, shown(effect, &record));
            }
        }
    }
    Ok(())
}

fn look_record(db: &Connection, task: &str, accepted_at: &str) -> Result<(i64, Option<String>)> {
    db.query_row(
        &format!("SELECT count(*), max(r.created_at) FROM {RETROS_LISTING_TASK} AND {AFTER_ACCEPTANCE_AND_LINK}"),
        [task, accepted_at],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .map_err(Into::into)
}

fn last_listed(db: &Connection, task: &str) -> Result<Option<String>> {
    db.query_row(
        &format!("SELECT max(r.created_at) FROM {RETROS_LISTING_TASK}"),
        [task],
        |row| row.get(0),
    )
    .map_err(Into::into)
}

pub(crate) fn summary(
    db: &Connection,
    tasks: &[Task],
    index: &mut serde_json::Value,
) -> Result<String> {
    let mut query = db.prepare(
        "SELECT json_extract(i.document,'$.object'), t.session
         FROM workspace_retros r JOIN workspace_interpretations i ON i.thread=r.thread
         LEFT JOIN workspace_threads t ON t.id=json_extract(i.document,'$.object')
         WHERE json_extract(i.document,'$.kind')='work'",
    )?;
    let routes = query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<String, Option<String>>>>()?;
    let effects = effects(db)?;
    let mains = Mains::read(db)?;
    let mut heading = String::from("이전 회고 후속 과제 · 개선 효과 미확인");
    let linked_empty = !tasks.iter().any(|t| routes.contains_key(&t.id));
    if linked_empty {
        heading.push_str("\n- 직접 연결된 과제 미확인");
    }
    let mut fresh = Vec::new();
    let mut awaiting = Vec::new();
    let mut unfinished = Vec::new();
    let mut all_ids = Vec::new();
    for task in tasks.iter().filter(|t| routes.contains_key(&t.id)) {
        let report = task.reports.last();
        let assessment = report.and_then(|r| task.assessment_for(r));
        let judge = mains.judge(task);
        let Some((effect, record)) = effect_of(db, task, &effects, &mains)? else {
            continue;
        };
        let accepted_at = if task.state.phase == Phase::Accepted {
            assessment
                .filter(|a| a.verdict == Verdict::Accept)
                .map(|a| a.recorded_at.clone())
        } else {
            None
        };
        let (looks, last_look) = match accepted_at.as_deref() {
            Some(at) => look_record(db, &task.id, at)?,
            None => (0, None),
        };
        let fresh_acceptance = accepted_at.is_some() && looks == 0;
        if !retro_action(task.state.phase, fresh_acceptance, effect) {
            continue;
        }
        all_ids.push(task.id.clone());
        let owner = routes[&task.id].as_deref().unwrap_or("미지정");
        let title = task.requirements().title.lines().next().unwrap_or_default();
        let phase = match task.state.phase {
            Phase::Ready => "착수 전".to_owned(),
            Phase::Running => "진행 중".to_owned(),
            Phase::Waiting => "대기".to_owned(),
            Phase::Reported => "판정 대기".to_owned(),
            Phase::Accepted => format!("과제 수락 · {}", shown(effect, &record)),
            Phase::Cancelled => unreachable!(),
        };
        let line = full_row(task, title, owner, &judge, &phase, assessment);
        let line = line.unwrap_or_else(|| match task.state.phase {
            Phase::Accepted => compact_accepted_row(&task.id, title, effect, &record),
            _ => compact_row(&task.id, title, &phase),
        });
        let row = Row {
            id: task.id.clone(),
            line,
            accepted_at: accepted_at.unwrap_or_default(),
            looks,
            last_look,
            last_listed: if task.state.phase == Phase::Accepted {
                None
            } else {
                last_listed(db, &task.id)?
            },
        };
        if task.state.phase == Phase::Accepted {
            if fresh_acceptance {
                fresh.push(row);
            } else {
                awaiting.push(row);
            }
        } else {
            unfinished.push(row);
        }
    }
    fresh.sort_by(|a, b| {
        a.accepted_at
            .cmp(&b.accepted_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    awaiting.sort_by(|a, b| {
        a.last_look
            .cmp(&b.last_look)
            .then_with(|| a.looks.cmp(&b.looks))
            .then_with(|| a.id.cmp(&b.id))
    });
    unfinished.sort_by(|a, b| {
        a.last_listed
            .cmp(&b.last_listed)
            .then_with(|| a.id.cmp(&b.id))
    });
    let parts = [fresh, awaiting, unfinished];
    let chosen = within(BODY_BUDGET.saturating_sub(heading.len()), parts);
    let mut body = heading;
    let mut chosen_ids = std::collections::HashSet::new();
    for row in chosen {
        body.push_str(&row.line);
        chosen_ids.insert(row.id);
    }
    let omitted: Vec<String> = all_ids
        .into_iter()
        .filter(|id| !chosen_ids.contains(id))
        .collect();
    if !omitted.is_empty() {
        index["tasks"] = serde_json::json!(omitted);
        body.push_str(&format!(
            "\n- 외 {}건 · 아래 생략 목록의 tasks 참조",
            omitted.len()
        ));
    }
    if !body.contains('\n') {
        body.push_str("\n- 진행 중이거나 새로 수락된 과제 없음");
    }
    body.push_str(
        "\n다음 같은 사건의 전후 근거와 새 실험 또는 보류 이유를 이 회고에 답글로 남기세요. 수락된 과제의 효과는 'ac:effect:improved|recurred|not-yet|stopped 과제ID 근거' 댓글로 남겨야 목록에서 빠집니다(improved·stopped만). improved의 근거는 '전 횟수/기회 -> 후 횟수/기회 설명이나 출처'입니다. 예: 9/12 -> 1/10 재촉 기록. 전후 기회가 각각 3번 이상이고, 이전 비율로 예상한 횟수보다 3번 이상 적으면서 절반 이하여야 효과 확인입니다. 아니면 이유와 함께 효과 미확인으로 남습니다.",
    );
    Ok(body)
}

#[cfg(test)]
mod tests;
