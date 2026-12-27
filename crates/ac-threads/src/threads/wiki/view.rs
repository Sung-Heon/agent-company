use super::{
    Result, files,
    generated::{self, File},
    types::*,
};
use crate::{
    journal::{self, generated::Phase, types::Task},
    threads::types::{Target, Thread},
};
use rusqlite::Connection;
use std::{
    borrow::Borrow,
    collections::{HashMap, HashSet},
    path::Path,
};

pub fn markdown(body: &str) -> String {
    sanitized_markdown(body, false)
}

fn parse(body: &str) -> pulldown_cmark::Parser<'_> {
    pulldown_cmark::Parser::new_ext(
        body,
        pulldown_cmark::Options::ENABLE_TABLES | pulldown_cmark::Options::ENABLE_STRIKETHROUGH,
    )
}

fn clean<'a>(
    sanitizer: &mut ammonia::Builder<'_>,
    events: impl Iterator<Item = pulldown_cmark::Event<'a>>,
) -> String {
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events);
    sanitizer
        .rm_tags(&["img"])
        .url_relative(ammonia::UrlRelative::Deny)
        .url_schemes(HashSet::from(["http", "https"]))
        .link_rel(Some("noopener noreferrer"))
        .clean(&html)
        .to_string()
}

fn sanitized_markdown(body: &str, published: bool) -> String {
    let references = parse(body).map(|event| {
        use pulldown_cmark::{Event, Tag};
        if let Event::Start(Tag::Link { dest_url, .. }) = &event
            && !dest_url.starts_with("//")
            && !dest_url
                .split(['/', '?', '#'])
                .next()
                .is_some_and(|s| s.contains(':'))
        {
            let reference = dest_url
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            return Event::InlineHtml(format!(r#"<a data-reference="{reference}">"#).into());
        }
        event
    });
    let mut sanitizer = ammonia::Builder::default();
    sanitizer.add_tag_attributes("a", &["data-reference"]);
    if published {
        sanitizer
            .add_tag_attributes("code", &["class"])
            .attribute_filter(|_, attr, value| {
                (attr != "class" || value == "language-mermaid").then(|| value.into())
            });
    }
    clean(&mut sanitizer, references)
}

/// Grounds Markdown: raw HTML in prose stays literal, code stays original.
/// Only Html/InlineHtml events are escaped; Code/CodeBlock bodies arrive as
/// Text, so they stay as written.
pub fn markdown_grounds(body: &str) -> String {
    fn escape_html(text: &str) -> String {
        let mut escaped = String::with_capacity(text.len() + 16);
        for ch in text.chars() {
            match ch {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                '"' => escaped.push_str("&quot;"),
                _ => escaped.push(ch),
            }
        }
        escaped
    }
    let mapped = parse(body).map(|event| match event {
        pulldown_cmark::Event::Html(value) | pulldown_cmark::Event::InlineHtml(value) => {
            pulldown_cmark::Event::Html(escape_html(&value).into())
        }
        other => other,
    });
    clean(&mut ammonia::Builder::default(), mapped)
}

pub fn render(content: &str, published: bool) -> Result<String> {
    let (_, body) = crate::frontmatter::parse::<serde_json::Value>(content)?;
    Ok(sanitized_markdown(body, published))
}

pub fn task_id(thread: &Thread) -> Option<&String> {
    match &thread.target {
        Target::Task { id } => Some(id),
        _ => None,
    }
}

// Proposals must follow the observed head. An adopted page must itself be that head.
pub fn current_and_covered(
    task: Option<&Task>,
    thread: &Thread,
    basis: Option<&Basis>,
    standing: generated::Standing,
) -> bool {
    let observed = &thread.context.basis;
    basis.is_some_and(|b| {
        super::current_at(task, b, standing, observed) && b.coverage == observed.coverage
    })
}

pub fn task_for<'a, T: Borrow<Task>>(
    tasks: &'a HashMap<&String, T>,
    thread: &Thread,
) -> Option<&'a Task> {
    task_id(thread).map(|id| tasks[id].borrow())
}

pub fn shown(
    thread: &Thread,
    task: Option<&Task>,
    mut proposal: Proposal,
    whole: Option<Vec<DecisionMade>>,
) -> Result<ProposalView> {
    let basis = proposal.basis.as_ref();
    let current = current_and_covered(task, thread, basis, super::standing(proposal.progress))
        && basis.is_some_and(|b| b.previous == thread.context.basis.previous);
    let html = match whole {
        Some(_) => render(&proposal.content, false)?,
        None => {
            proposal.content.clear();
            String::new()
        }
    };
    Ok(ProposalView {
        current,
        html,
        review_ready: false,
        status: String::new(),
        critique_status: String::new(),
        reviews_digest: String::new(),
        reviews: Vec::new(),
        decisions: whole.unwrap_or_default(),
        proposal,
    })
}

pub fn assess(db: &Connection, view: &mut ProposalView, task: Option<&Task>) -> Result<()> {
    let (ready, reviews) = super::reviews::assessed(db, &view.proposal, task)?;
    let standing = super::standing(view.proposal.progress);
    view.review_ready = ready;
    view.status = generated::proposal_label(standing, view.current, ready);
    let required = view.proposal.critique.as_ref();
    view.critique_status =
        generated::critique_label(required.map(|c| u64::from(c.required)), ready);
    view.reviews_digest = super::reviews::digest(&reviews)?;
    view.reviews = reviews;
    Ok(())
}

pub fn publications<T: Borrow<Task>>(
    db: &Connection,
    root: &Path,
    visible: &HashMap<&str, (&Thread, bool)>,
    tasks: &HashMap<&String, T>,
    proposals: &[ProposalView],
) -> Result<Vec<PublicationView>> {
    let mut publications = vec![];
    let mut statement = db.prepare(
        "SELECT document,state,resolved_at,problem FROM workspace_publications ORDER BY sequence",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (encoded, state, resolved_at, mut problem) = row?;
        let publication: Publication = serde_json::from_str(&encoded)?;
        if let Some((thread, read)) = visible.get(publication.thread.as_str()) {
            let (file, content) = match files::observe(root, &publication.path, &publication.digest)
            {
                Ok(found) => (Some(found.state), found.content),
                Err(e) => {
                    problem = Some(e.to_string());
                    (None, None)
                }
            };
            let observation = match file {
                Some(File::Missing) => "missing",
                Some(File::Matching) => "matching",
                Some(File::Different) => "different",
                None => "unavailable",
            };
            let is_head = thread.context.basis.previous.as_ref() == Some(&publication.id);
            let proposal = proposals
                .iter()
                .find(|p| p.proposal.id == publication.proposal)
                .ok_or("Publication has no visible proposal")?;
            let is_current = is_head
                && observation == "matching"
                && current_and_covered(
                    task_for(tasks, thread),
                    thread,
                    publication.basis.as_ref(),
                    super::standing(publication.progress),
                )
                && proposal.review_ready;
            let mut decisions = vec![];
            let mut html = None;
            if *read
                && state == "published"
                && let Some(text) = content
            {
                let recorded =
                    super::decisions_before(db, &publication.thread, Some(&publication.proposal))?;
                let appendix = super::canonical_appendix(&publication.thread, &recorded);
                let article = if let Some(body) = text.strip_suffix(&appendix) {
                    decisions = recorded;
                    body
                } else {
                    &text
                };
                html = Some(render(article, true)?);
            }
            publications.push(PublicationView {
                current: is_current,
                status: generated::conclusion_label(
                    super::standing(publication.progress),
                    is_current,
                    file,
                    publication.basis.is_some(),
                ),
                head: is_head,
                state,
                resolved_at,
                problem,
                observation: observation.into(),
                html,
                decisions,
                raised: [],
                publication,
            });
        }
    }
    Ok(publications)
}

pub fn owed<T: Borrow<Task>>(
    db: &Connection,
    threads: &[Thread],
    tasks: &HashMap<&String, T>,
    proposals: &[ProposalView],
) -> Result<Vec<Owed>> {
    let mains = crate::threads::lifecycle::Mains::read(db)?;
    let mut owed: Vec<Owed> = Vec::new();
    for thread in threads {
        let task = task_for(tasks, thread);
        let completed = task.is_some_and(|t| t.state.phase == Phase::Accepted)
            || super::resolved(db, &thread.id)?;
        let published = thread.context.basis.previous.is_some();
        let outstanding = generated::wiki_outstanding(completed, published);
        if outstanding {
            let proposed = proposals
                .iter()
                .any(|p| p.current && p.proposal.thread == thread.id);
            let owner = task
                .map(|t| mains.judge(t))
                .filter(|c| !c.trim().is_empty());
            let owner = owner.as_deref().unwrap_or("main");
            owed.push(Owed {
                thread: thread.id.clone(),
                task: task_id(thread).cloned(),
                owner: owner.to_owned(),
                label: generated::wiki_owed_label(owner, proposed),
                needs_new_proposal: generated::needs_new_proposal(outstanding, proposed),
            });
        }
    }
    Ok(owed)
}

pub fn project(db: &Connection, root: &Path, threads: &[Thread]) -> Result<Wiki> {
    // Proposals and publications share one read. The supplied threads define visibility and order.
    // Index only this reader's threads. The vector keeps decision order, including
    // conversations with no proposal. Published files use their own historical cutoff.
    let mut decisions_made = Vec::new();
    let mut visible = HashMap::new();
    let mut made = HashMap::new();
    // Keep first-visible order for the cards. The SQL target key also covers secondary discussions.
    let mut order = vec![];
    let mut tasks = HashMap::new();
    for thread in threads {
        if let Some(id) = task_id(thread)
            && let std::collections::hash_map::Entry::Vacant(entry) = tasks.entry(id)
        {
            entry.insert(super::task(db, id)?);
            order.push(id);
        }
        let start = decisions_made.len();
        decisions_made.extend(super::decisions_for(db, &thread.id)?);
        made.insert(thread.id.as_str(), start..decisions_made.len());
        visible.insert(thread.id.as_str(), (thread, true));
    }
    let mut proposals = vec![];
    for proposal in journal::store::query::<Proposal>(
        db,
        "SELECT document FROM workspace_proposals ORDER BY sequence",
        [],
    )? {
        if let Some((thread, _)) = visible.get(proposal.thread.as_str()) {
            let task = task_for(&tasks, thread);
            let decisions = decisions_made[made[thread.id.as_str()].clone()].to_vec();
            let mut view = shown(thread, task, proposal, Some(decisions))?;
            assess(db, &mut view, task)?;
            proposals.push(view);
        }
    }
    let publications = publications(db, root, &visible, &tasks, &proposals)?;
    let owed = owed(db, threads, &tasks, &proposals)?;
    let mut report_reviews = vec![];
    for id in order {
        let task = &tasks[id];
        let conversations: Vec<(&Proposal, &[RecordedReview])> = proposals
            .iter()
            .filter(|p| task_id(visible[p.proposal.thread.as_str()].0) == Some(id))
            .map(|p| (&p.proposal, p.reviews.as_slice()))
            .collect();
        report_reviews.extend(super::reviews::cards(task, &conversations));
    }
    Ok(Wiki {
        proposals,
        publications,
        owed,
        decisions_made,
        report_reviews,
    })
}

pub fn download(root: &Path, id: &str) -> Result<String> {
    let db = Connection::open_with_flags(
        root.join("journal.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let publication = published(&db, id)?;
    files::observe(root,&publication.path,&publication.digest)?.content.ok_or_else(|| "The published file is missing or changed; inspect it before using it as verified knowledge".into())
}

pub fn published(db: &Connection, id: &str) -> Result<Publication> {
    journal::store::load(
        db,
        "SELECT document FROM workspace_publications WHERE id=?1 AND state='published'",
        id,
    )
}
