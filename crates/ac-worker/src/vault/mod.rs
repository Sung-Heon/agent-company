//! Local operator CLI and the worker start's key reader. No workspace route ever receives a value or a key.
mod document;
mod hidden;
mod sealed;
mod set;
use super::Result;
use document::{LIMIT, names, settings};
use serde_json::json;
use std::{
    io::{self, IsTerminal, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

const WORKER_KEY_SLUG: &str = "ac";
const WORKER_KEY_DESTINATION_PREFIX: &str = "worker-";

pub fn worker_provider_key(home: &Path, agent: &str, variable: &str) -> Option<String> {
    let destination = format!("{WORKER_KEY_DESTINATION_PREFIX}{agent}");
    let document = sealed::Vault::open_for_reading(home, WORKER_KEY_SLUG, &destination)
        .and_then(|vault| vault.read())
        .ok()?;
    let value = settings(&document).ok()?.get(variable)?.one_line?;
    Some(value.to_owned())
}

pub fn optional_setting(
    home: &Path,
    slug: &str,
    destination: &str,
    name: &str,
) -> Result<Option<String>> {
    let keys = home.join(".config/agent-company/vault");
    let data = home.join(".local/share/ac-vault");
    if !keys.is_dir() || !data.is_dir() {
        return Ok(None);
    }
    let document = match sealed::Vault::open_for_reading(home, slug, destination)
        .and_then(|vault| vault.read())
    {
        Ok(document) => document,
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let values = settings(&document)?;
    let Some(setting) = values.get(name) else {
        return Ok(None);
    };
    if !setting.ready {
        return Err(format!("Vault setting {name} is empty").into());
    }
    setting
        .one_line
        .map(|value| Some(value.to_owned()))
        .ok_or_else(|| format!("Vault setting {name} must be a single-line value").into())
}
const HELP: &str = "usage: ac vault import|verify|list|rotate|delete SLUG DESTINATION
       ac vault set SLUG DESTINATION NAME [NAME ...]
       ac vault deliver SLUG DESTINATION -- PROGRAM [ARG ...]

import reads a complete UTF-8 .env from redirected stdin (1 MiB, 128 unique
NAME=value assignments, optional export and quoted values). No expansion.
Each of up to 256 scopes gets a fresh key on replacement. Use a completed
source file or a transport that detects truncation before forwarding input.
set asks for each NAME with echo off. Wait for each prompt and enter one
line without control characters. Editing keys are unsupported. Ctrl-C
cancels without Enter. Other names keep their values. Without a terminal,
give one line per NAME on stdin. Empty input, EOF or cancellation leaves
the vault unchanged. Use import for worker profiles.
verify reads stdin and returns 0 for identical bytes or 1 for a mismatch.
list, import and rotate report names and nonempty flags. For ac worker-*
the flags mean readable as a worker value here. Check profile admission
with worker list on each machine.
rotate changes the encryption key. Replace upstream values via import.
delete removes this destination and its local keys. Backups are unaffected.
deliver sends exact bytes to a trusted deployment receiver on stdin. Its
output is discarded. The caller authorizes that program to read all values
in this scope. Run only under a dedicated trusted account. Never supply
values as arguments. Errors exit 2.

Destinations of ac that begin with worker- hold the provider key of a
worker CLI profile, named worker- and that CLI. A worker start on this
machine reads the one variable its profile names, from a single line holding
a plain bare value or plain quotes without a backslash. A space followed
by # starts a comment after a bare value.

Key files live under ~/.config/agent-company/vault and ciphertext under
~/.local/share/ac-vault. Keep both private and back them up
separately. Processes running as this user have access to both.";

pub fn run(args: &[String]) -> Result<bool> {
    if args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(true);
    }
    let [op, slug, destination, rest @ ..] = args else {
        return Err(HELP.into());
    };
    validate_target(slug, destination)?;
    let worker = slug == WORKER_KEY_SLUG && destination.starts_with(WORKER_KEY_DESTINATION_PREFIX);
    let bytes = match (op.as_str(), rest) {
        ("set", names @ [_, ..]) => return set::run(slug, destination, names, worker),
        ("import", []) => {
            let input = input()?;
            settings(&input)?;
            sealed::Vault::open(slug, destination, true)?.replace(Some(&input))?
        }
        ("verify", []) => {
            let candidate = input()?;
            let bytes = sealed::Vault::open(slug, destination, false)?.read()?;
            return Ok(crate::storage::digest(&candidate) == crate::storage::digest(&bytes));
        }
        ("list", []) => sealed::Vault::open(slug, destination, false)?.read()?,
        ("rotate", []) => sealed::Vault::open(slug, destination, false)?.replace(None)?,
        ("delete", []) => {
            sealed::Vault::open(slug, destination, false)?.delete()?;
            return Ok(true);
        }
        ("deliver", [sep, program, args @ ..]) if sep == "--" => {
            let bytes = sealed::Vault::open(slug, destination, false)?.read()?;
            let mut child = Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let sent = child.stdin.take().unwrap().write_all(&bytes);
            if !child.wait()?.success() || sent.is_err() {
                return Err("Deployment receiver failed".into());
            }
            return Ok(true);
        }
        _ => return Err(HELP.into()),
    };
    writeln!(
        io::stdout().lock(),
        "{}",
        json!({"slug":slug,"destination":destination,"settings":names(&bytes, worker)?})
    )?;
    Ok(true)
}

pub(crate) fn validate_target(slug: &str, destination: &str) -> Result<()> {
    if !super::repositories::generated::slug(super::provider::generated::provider_kind(slug), slug)
        || slug.len() > 32
        || !destination.starts_with(|c: char| c.is_ascii_alphanumeric())
        || destination.len() > 63
        || !destination
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("Invalid repository slug or deployment destination".into());
    }
    Ok(())
}

fn input() -> Result<Vec<u8>> {
    if io::stdin().is_terminal() {
        return Err("Redirect a complete .env on stdin".into());
    }
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err("Input exceeds 1 MiB".into());
    }
    Ok(bytes)
}
