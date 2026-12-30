use std::path::{Path, PathBuf};

mod catalog;
mod expressions;
mod source;
mod workspace;
pub use catalog::{Lifetime, NoticeEntry, validate_catalog};
pub use source::{Issue, audit_source};
pub use workspace::audit_workspace;
#[cfg(test)]
mod tests;

fn lifetime_text(lifetime: &Lifetime) -> String {
    match lifetime {
        Lifetime::Cause => "cause resolved".into(),
        Lifetime::NextInput => "next input".into(),
        Lifetime::Time(ms) => format_ms(*ms),
        Lifetime::FirstOf(triggers) => triggers
            .iter()
            .map(|trigger| match trigger.kind.as_str() {
                "time" => format_ms(trigger.ms.unwrap_or_default()),
                _ => "next input".to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" or "),
    }
}

fn format_ms(ms: f64) -> String {
    if ms.fract() == 0.0 {
        format!("{} ms", ms as u64)
    } else {
        format!("{ms} ms")
    }
}

pub fn run(args: &[String], usage: &str) -> Result<bool, String> {
    let mut list = false;
    let mut dir: Option<PathBuf> = None;
    for arg in args {
        if arg == "--list" {
            list = true;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option {arg}\n{}", usage));
        } else if dir.replace(PathBuf::from(arg)).is_some() {
            return Err(format!("one directory only\n{}", usage));
        }
    }
    let root = match dir {
        Some(path) => path,
        None if Path::new("src/shared/notices.json").is_file() => PathBuf::from("src"),
        None if Path::new("web/src/shared/notices.json").is_file() => PathBuf::from("web/src"),
        None => {
            return Err("cannot find src/shared/notices.json; pass the web/src directory".into());
        }
    };
    let audit = audit_workspace(&root).map_err(|error| error.to_string())?;
    if list {
        println!("| id | role | lifetime | disappears |");
        println!("|---|---|---|---|");
        for (id, entry) in &audit.entries {
            println!(
                "| {id} | {} | {} | {} |",
                entry.role,
                lifetime_text(&entry.lifetime),
                entry.disappears.replace('|', "\\|")
            );
        }
        let blank = audit
            .entries
            .values()
            .filter(|entry| entry.disappears.trim().is_empty())
            .count();
        println!(
            "\n{} notices; {blank} without a lifetime condition.",
            audit.entries.len()
        );
    }
    for issue in &audit.issues {
        eprintln!("{}:{}: {}", issue.file, issue.line, issue.message);
    }
    if !audit.issues.is_empty() {
        eprintln!(
            "\nNotice guard found {} issue{}.",
            audit.issues.len(),
            if audit.issues.len() == 1 { "" } else { "s" }
        );
        return Ok(false);
    }
    if !list {
        println!(
            "Notice guard passed: {} catalog entries, every notice has a lifetime.",
            audit.entries.len()
        );
    }
    Ok(true)
}
