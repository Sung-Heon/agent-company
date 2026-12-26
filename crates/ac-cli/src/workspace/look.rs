use super::Result;
use ac_agents::copy::Scratch;
pub(super) use ac_landing::look::serve;
use ac_landing::look::serve_and_capture;
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

pub const HELP: &str = "usage: ac workspace look STORE [OUTDIR]

Serve a read-only copy of STORE with the installed build (STORE/runtime/current)
on a free loopback port, capture level 0, repository zoom, goal whiteboard, a
post-it, the file explorer and the company links index at 390x844 touch and
1280x800 (12 photographs), and evaluate the machine-checkable product rules
(no duplicate information, squares only, numbers carry sources, no horizontal
scroll, no shortcut to what is already on screen) per screen. A failed rule fails the automatic
installation comparison and prints on a manual look.
Photographs and the rule list go to OUTDIR (default ./look-<date>).

The copy is made, kept and removed as `ac workspace copy --help` says, except that
an interrupted look leaves its copy to the next run.
Stored data is preserved and the service stays running.
SQLite may update reader marks in journal.sqlite3-shm.
The capture script is web/playwright.config.ts of the ac checkout
run from, or the directory named by AC_LOOK_WEB_DIR; run `cargo xtask web-bootstrap`
there first, or the command says so and stops without touching anything.";

pub fn node_command() -> Command {
    Command::new("node")
}

pub fn run(args: &[&str]) -> Result<()> {
    match args {
        [store, out @ ..] if out.len() <= 1 => look(store, out.first().copied()),
        _ => Err(HELP.into()),
    }
}

fn look(store: &str, out: Option<&str>) -> Result<()> {
    let store = Path::new(store);
    if !store.is_dir() {
        return Err(format!("{} is not a workspace store directory", store.display()).into());
    }
    let current = store.join("runtime/current");
    let missing = || {
        format!(
            "No installed build at {}; install the build first (./install.sh)",
            current.display()
        )
    };
    let runtime = current.canonicalize().map_err(|_| missing())?;
    let ac = runtime.join("ac");
    let assets = runtime.join("workspace");
    if !ac.is_file() || !assets.join("index.html").is_file() {
        return Err(missing().into());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let out = match out {
        Some(out) => PathBuf::from(out),
        None => PathBuf::from(format!("look-{stamp}")),
    };
    let store = store.canonicalize()?;
    let absolute = if out.is_absolute() {
        out.clone()
    } else {
        std::env::current_dir()?.join(&out)
    };
    let ancestor = absolute
        .ancestors()
        .find(|path| path.exists())
        .ok_or("Capture folder has no existing ancestor")?
        .canonicalize()?;
    if ancestor.starts_with(&store) {
        return Err(format!(
            "The capture folder {} is inside the store {}; nothing is captured",
            out.display(),
            store.display()
        )
        .into());
    }
    crate::storage::create_directory(&out)?;
    let out = out.canonicalize()?;
    let scratch = Scratch::claim(&store)?;
    serve_and_capture(
        node_command,
        &store,
        &ac,
        &assets,
        &out,
        scratch.path(),
        None,
    )?;
    scratch.remove()
}
