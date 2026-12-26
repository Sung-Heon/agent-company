use ac_cli::workspace;
use ac_docs::{company, docs, issues, mutation};
use ac_journal::journal;
use ac_sessions::{conversations, slots};
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    match run() {
        Ok(valid) => ExitCode::from(u8::from(!valid)),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let usage = "usage: ac company|docs|conversations|issues|journal|slot|vault|tailscale|worker|workspace|mutation COMMAND ...\n\n  vault           Manage encrypted deployment settings by repository and destination.\n  tailscale       Propose Tailscale access rules and print fixed farm-name MCP URLs.\n  mutation        Run translated-rule mutation checks in a disposable slot.\n  workspace       Serve browser intake and durable session inboxes.\n  worker          Start one agent session for a task in a work slot and follow it to its report.\n  slot            Claim one of the machine's fixed work slots: a Git worktree and a scratch folder.\n  journal         Trace missions, sorties, evidence and consumer acceptance.\n  company         Describe the company vocabulary and structure.\n  docs            Check document metadata and typed relations.\n  conversations   Preserve agent sessions' messages and hand sessions over.\n  issues          Check drafts and record recoverable GitHub writes.\n\nUse ac COMMAND --help for inputs, effects and recovery instructions.\nExit status: 0 success, 1 rejected checks, 2 unavailable input or an operation error.";
    let rest = args.get(1..).unwrap_or_default();
    let done = |ran: ac_agents::Result<()>| ran.map(|()| true).map_err(|error| error.to_string());
    match args.first().map(String::as_str) {
        Some("mutation") => mutation::run(rest).map_err(|error| error.to_string()),
        Some("vault") => workspace::vault::run(rest).map_err(|error| error.to_string()),
        Some("tailscale") => done(workspace::tailscale::run(rest)),
        Some("workspace") => done(workspace::run(rest)),
        Some("worker") => match workspace::check_worker(rest) {
            Some(fine) => fine.map_err(|error| error.to_string()),
            None => done(workspace::run_worker(rest)),
        },
        Some("slot") => done(slots::run(rest)),
        Some("company") => company::run(rest),
        Some("journal") => done(journal::run(rest)),
        Some("conversations") => {
            conversations::run(rest, workspace::ask_hook, workspace::recorded_deliveries)
                .map_err(|error| error.to_string())
        }
        Some("issues") => issues::run(rest).map_err(|error| error.to_string()),
        Some("docs") => docs::run(rest, workspace::look::node_command),
        Some("--version") if rest.is_empty() => {
            println!("ac {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        Some("--help" | "-h") if rest.is_empty() => {
            println!("{usage}");
            Ok(true)
        }
        _ => Err(usage.into()),
    }
}
