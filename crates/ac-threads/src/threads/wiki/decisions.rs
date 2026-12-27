use super::{Result, generated, types::DecisionMade};
use rusqlite::{Connection, params};

pub fn decisions_for(db: &Connection, thread: &str) -> Result<Vec<DecisionMade>> {
    decisions_before(db, thread, None)
}

pub(super) fn decisions_before(
    db: &Connection,
    thread: &str,
    proposal: Option<&str>,
) -> Result<Vec<DecisionMade>> {
    let mut stmt = db.prepare_cached(
        "WITH cutoff AS (SELECT sequence FROM workspace_requests WHERE key=?2)
         SELECT q.id, a.id, COALESCE((
             SELECT m.body FROM workspace_amendments m JOIN workspace_requests r ON r.key=m.id
             WHERE m.comment=q.id AND (?2 IS NULL OR r.sequence < (SELECT sequence FROM cutoff))
             ORDER BY m.sequence DESC LIMIT 1), asked.body), answered.body
         FROM workspace_questions q JOIN workspace_answers a ON a.question=q.id
         JOIN workspace_comments asked ON asked.id=q.id
         JOIN workspace_comments answered ON answered.id=a.id
         WHERE q.thread=?1 AND (?2 IS NULL OR (SELECT sequence FROM workspace_requests WHERE key=coalesce(json_extract(q.document,'$.recognition.key'),a.id)) < (SELECT sequence FROM cutoff))
         ORDER BY q.sequence",
    )?;
    Ok(stmt
        .query_map(params![thread, proposal], |row| {
            Ok(DecisionMade {
                thread: thread.into(),
                question: row.get(0)?,
                answer: row.get(1)?,
                question_body: row.get(2)?,
                answer_body: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn strip_decisions_section(markdown: &str) -> String {
    let mut kept = Vec::new();
    let mut skipping = false;
    for line in markdown.lines() {
        let trimmed = line.trim_end();
        if trimmed == "## Decisions Made" || trimmed == "## Decisions made" {
            skipping = true;
            continue;
        }
        if skipping && trimmed.starts_with("## ") {
            skipping = false;
        }
        if !skipping {
            kept.push(line);
        }
    }
    let mut joined = kept.join("\n");
    while joined.ends_with('\n') {
        joined.pop();
    }
    if joined.is_empty() {
        "No conclusion stated.".to_owned()
    } else {
        joined
    }
}

pub(super) fn canonical_appendix(thread: &str, decisions: &[DecisionMade]) -> String {
    if decisions.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\n## Decisions Made\n");
    for decision in decisions {
        out.push_str(&format!("\n### {}\n\n", decision.question));
        out.push_str(&format!("Question: {}\n\n", decision.question_body.trim()));
        out.push_str(&format!("Answered: {}\n\n", decision.answer_body.trim()));
        out.push_str(&format!(
            "Source: thread {} · question {} · answer {}\n",
            thread, decision.question, decision.answer
        ));
    }
    out
}

pub(super) fn with_decisions_appendix(
    markdown: &str,
    thread: &str,
    decisions: &[DecisionMade],
) -> String {
    let stripped = strip_decisions_section(markdown);
    stripped + &canonical_appendix(thread, decisions)
}

pub(super) fn decisions_complete(content: &str, decisions: &[DecisionMade]) -> bool {
    if decisions.is_empty() {
        return true;
    }
    let Some(pos) = content.find("## Decisions Made") else {
        return false;
    };
    let section = &content[pos..];
    let section_present = generated::decisions_section_required(true);
    let all_listed = decisions
        .iter()
        .all(|decision| section.contains(&decision.question) && section.contains(&decision.answer));
    generated::decisions_ready(section_present, all_listed)
}
