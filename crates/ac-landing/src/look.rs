pub(crate) mod png;
pub(crate) mod rules;
use crate::Result;
use ac_agents::copy::copy_store;
use std::{
    fmt, fs,
    net::TcpListener,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

#[derive(Debug)]
pub enum CaptureFailure {
    Unavailable(String),
    Invalid(String),
    ServerExit(String),
    ServerUnavailable(String),
}

impl CaptureFailure {
    pub(crate) fn unavailable(error: impl fmt::Display) -> Self {
        Self::Unavailable(error.to_string())
    }

    fn invalid(error: impl fmt::Display) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl fmt::Display for CaptureFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(error)
            | Self::Invalid(error)
            | Self::ServerExit(error)
            | Self::ServerUnavailable(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for CaptureFailure {}

fn normalized(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn safe_observation(text: &str, token: &str) -> String {
    let redacted = text.replace(token, "[redacted]");
    let characters = redacted.chars().collect::<Vec<_>>();
    let start = characters.len().saturating_sub(4096);
    normalized(characters[start..].iter().collect::<String>().as_bytes())
}

fn free_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn web_dir(checkout: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("AC_LOOK_WEB_DIR") {
        let dir = PathBuf::from(dir);
        if dir.join("playwright.config.ts").is_file() {
            return Ok(dir);
        }
        return Err(format!(
            "AC_LOOK_WEB_DIR {} holds no playwright.config.ts",
            dir.display()
        )
        .into());
    }
    let mut dir = checkout
        .map(Path::to_owned)
        .map_or_else(std::env::current_dir, Ok)?;
    loop {
        let web = dir.join("web");
        if web.join("playwright.config.ts").is_file() && web.join("package.json").is_file() {
            return Ok(web);
        }
        match dir.parent().filter(|_| checkout.is_none()) {
            Some(parent) => dir = parent.to_path_buf(),
            None => {
                return Err(
                    "Run `ac workspace look` from the ac checkout (cargo xtask web-bootstrap there first), or set AC_LOOK_WEB_DIR to its web directory"
                        .into(),
                );
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
use ac_agents::runner::stop_child as stop_server;
#[cfg(target_os = "linux")]
use ac_agents::runner::stop_child_now as stop_server;
use ac_agents::runner::{self, key_text};

#[derive(Clone, Copy)]
pub struct Fixture<'a> {
    pub repositories: &'a Path,
    pub checkout: &'a Path,
    pub automatic: bool,
}

pub fn serve_and_capture(
    node: fn() -> Command,
    store: &Path,
    ac: &Path,
    assets: &Path,
    out: &Path,
    scratch: &Path,
    fixture: Option<Fixture<'_>>,
) -> std::result::Result<(), CaptureFailure> {
    let copy = scratch.join("store");
    copy_store(store, &copy).map_err(CaptureFailure::unavailable)?;
    let port = free_port().map_err(CaptureFailure::unavailable)?;
    let address = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");
    let this = std::env::current_exe().map_err(CaptureFailure::unavailable)?;
    let direct = ac.canonicalize().map_err(CaptureFailure::unavailable)? == this;
    let mut command = Command::new(if cfg!(target_os = "linux") {
        Path::new("/proc/self/exe")
    } else {
        &this
    });
    command.arg("workspace");
    if direct {
        command.arg("serve");
    } else {
        command
            .arg("look-serve")
            .arg(std::process::id().to_string())
            .arg(ac);
    }
    command
        .arg(&copy)
        .arg(assets)
        .arg(&address)
        .arg(&origin)
        .stdin(Stdio::piped())
        .env_clear()
        .env("HOME", scratch)
        .env("XDG_RUNTIME_DIR", scratch)
        .stdout(Stdio::piped());
    if direct {
        command.arg("--exit-on-stdin-close");
    }
    let automatic = fixture.as_ref().is_some_and(|f| f.automatic);
    let landing = fixture.is_some();
    let server_error = runner::BoundedTail::default();
    command.stderr(Stdio::piped());
    if let Some(fixture) = &fixture {
        command.env("AC_REPOSITORIES", fixture.repositories);
    } else if let Some(file) = super::repositories::host_file() {
        command.env("AC_REPOSITORIES", file);
    }
    command.process_group(0);
    let mut child = command
        .spawn()
        .map_err(|e| CaptureFailure::ServerUnavailable(e.to_string()))?;
    server_error.drain(child.stderr.take().expect("stderr is piped above"));
    if let Err(mut error) = server::wait_listening(&mut child) {
        stop_server(&mut child);
        let note = server_error.text();
        if !note.is_empty()
            && let CaptureFailure::ServerExit(detail) | CaptureFailure::ServerUnavailable(detail) =
                &mut error
        {
            detail.push_str(&format!("; server stderr: {note}"));
        }
        return Err(error);
    }
    let mut validating = false;
    let outcome = (|| -> Result<()> {
        let token = key_text(ac, &copy)?;
        let web = web_dir(fixture.map(|f| f.checkout))?;
        fs::create_dir_all(out)?;
        let measurements = scratch.join("measurements.json");
        let observation = scratch.join("observation");
        let complete = scratch.join("complete");
        let browser_owner = scratch.join("browser-owner");
        let mut driver = node();
        driver
            .arg(web.join("playwright.config.ts"))
            .current_dir(&web)
            .env("AC_LOOK_ORIGIN", &origin)
            .env("AC_LOOK_OUTDIR", out)
            .env("AC_LOOK_TOKEN", &token)
            .env("AC_LOOK_MEASUREMENTS", &measurements)
            .env("AC_LOOK_OBSERVATION", &observation)
            .env("AC_LOOK_COMPLETE", &complete)
            .env("AC_LOOK_BROWSER_OWNER", &browser_owner);
        if let Err(error) = runner::bounded_diagnostic_for(
            "Screen browser",
            driver,
            &[],
            Duration::from_secs(300),
            Some(&token),
        ) {
            runner::stop_owned_group(&browser_owner);
            let mut message = error.to_string();
            if observation.is_file() {
                validating = true;
                let observed = fs::read_to_string(&observation).unwrap_or_default();
                message.push_str(&format!(
                    "; observed: {}",
                    safe_observation(&observed, &token)
                ));
                return Err(message.into());
            }
            if !complete.is_file() && !measurements.is_file() {
                return Err(message.into());
            }
        }
        validating = complete.is_file() || measurements.is_file();
        if !measurements.is_file() {
            return Err(format!(
                "{} exited without measurements. Update that checkout to a revision with the capture script, and run the Node version its package.json names",
                web.join("playwright.config.ts").display()
            )
            .into());
        }
        let failed = rules::report(&origin, out, &measurements, landing)?;
        if !automatic {
            for line in failed {
                println!("{line}");
            }
            if fixture.is_none() {
                println!("Captured into {}", out.display());
            }
        }
        Ok(())
    })();
    let exit = match outcome {
        Err(_) if !validating => server::exited(&mut child),
        _ => None,
    };
    stop_server(&mut child);
    match outcome {
        Ok(()) => Ok(()),
        Err(error) if validating => Err(CaptureFailure::invalid(error)),
        Err(error) => Err(match exit {
            Some(status) => CaptureFailure::ServerExit(format!(
                "The disposable server exited: {status}; {error}; server stderr: {}",
                server_error.text()
            )),
            None => CaptureFailure::unavailable(error),
        }),
    }
}

mod server;
pub use server::serve;
