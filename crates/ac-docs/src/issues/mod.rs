mod draft;
mod generated;
mod github;
mod markdown;
mod writes;

use draft::{draft_facts, read_draft};
use serde_json::{Value, json};
use std::path::Path;

use ac_agents::Result;

pub fn note_template() -> &'static str {
    generated::NOTE_TEMPLATE
}

pub const NOTE_BASELINE: &str = generated::NOTE_BASELINE;

pub fn note_errors(listed: bool, note: Option<(Option<&Value>, &str)>) -> Vec<String> {
    let (key, value) = generated::NOTE_MARKER;
    let (metadata, body) = note.unwrap_or_default();
    let marked = metadata.and_then(|data| data.get(key)?.as_str()) == Some(value);
    match markdown::facts(true, marked, if marked { body } else { "" }) {
        Ok(facts) => generated::check_note(note.is_some(), listed, &facts),
        Err(error) => vec![error.to_string()],
    }
}

pub const USAGE: &str = "usage: ac issues template work|design\n       ac issues check DRAFT\n       ac issues create STORE OWNER/REPO DRAFT\n       ac issues inspect OWNER/REPO NUMBER\n       ac issues update STORE OWNER/REPO NUMBER DRAFT\n       ac issues reconcile STORE OWNER/REPO KEY NUMBER";

const HELP: &str = "Validate issue drafts and retain the intent and receipt of GitHub writes.

  template    Print a Markdown draft with YAML key, title and labels.
  check       Print draft violations as JSON without writing to GitHub.
  create      Validate and create an issue using the installed, authenticated gh CLI.
  inspect     Read an issue and the expected fingerprint needed for an update.
  update      Replace the desired title, labels and body; set expected in the draft first.
  reconcile   Recover an uncertain write by checking an exact matching GitHub issue.

STORE is a persistent directory outside the checkout; DRAFT is a local Markdown file.
Use an explicit OWNER/REPO and a unique key for each intended write. Reuse that key
with identical content when recovering the same write; completed writes replay their
saved receipt. An uncertain attempt blocks automatic retries until reconciled.
Read before updating: a changed fingerprint is rejected. External GitHub writers
can still race after inspection; the adapter does not provide a GitHub-wide lock.

Exit status: 0 success, 1 rejected check, 2 invalid input or an operation error.";

pub fn run(args: &[String]) -> Result<bool> {
    let values: Vec<_> = args.iter().map(String::as_str).collect();
    match values.as_slice() {
        ["--help" | "-h"]
        | [
            "template" | "check" | "create" | "inspect" | "update" | "reconcile",
            "--help" | "-h",
        ] => println!("{USAGE}\n\n{HELP}"),
        ["template", kind @ ("work" | "design")] => {
            let template = if *kind == "design" {
                include_str!("../../../../.github/ISSUE_TEMPLATE/Design.md")
            } else {
                include_str!("../../../../.github/ISSUE_TEMPLATE/Work.md")
            };
            let body = template
                .strip_prefix("---\n")
                .and_then(|s| s.split_once("\n---\n"))
                .ok_or("invalid embedded issue template")?
                .1;
            println!(
                "---\nkey: replace-with-a-unique-write-key\ntitle: \"\"\nlabels: {}\n---\n{}",
                if *kind == "design" { "[design]" } else { "[]" },
                body.trim()
            );
        }
        ["check", path] => {
            let errors = generated::check(&draft_facts(&read_draft(Path::new(path))?)?);
            println!("{}", serde_json::to_string_pretty(&errors)?);
            return Ok(errors.is_empty());
        }
        ["inspect", repo, number] => {
            let issue = github::read(repo, number)?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({"expected": github::fingerprint(&issue)?, "issue": issue})
                )?
            );
        }
        ["create", store, repo, path] => submit(store, repo, None, path)?,
        ["update", store, repo, number, path] => submit(store, repo, Some(number), path)?,
        ["reconcile", store, repo, key, number] => {
            let result = writes::reconcile(Path::new(store), repo, key, number)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        _ => return Err(USAGE.into()),
    }
    Ok(true)
}

fn submit(store: &str, repo: &str, number: Option<&str>, path: &str) -> Result<()> {
    let draft = read_draft(Path::new(path))?;
    let errors = generated::check(&draft_facts(&draft)?);
    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }
    let result = writes::submit(Path::new(store), repo, number, &draft)?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

#[test]
fn every_translated_rule_matches_its_lean_definition_on_every_sample() {
    crate::test_lean::compare("issues", &[("issues", generated::rule)]);
}
