use std::{
    env,
    path::PathBuf,
    process::{Command, Output},
    sync::{Mutex, OnceLock},
};

pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub static LEASE_FDS: OnceLock<String> = OnceLock::new();
pub static FAILED: Mutex<Option<String>> = Mutex::new(None);

pub fn stopped() -> bool {
    FAILED.lock().unwrap().is_some()
}

pub fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    if let Some(fds) = LEASE_FDS.get() {
        cmd.env("AC_VERIFY_LEASE_FDS", fds);
    }
    for key in env::vars_os().map(|(key, _)| key) {
        if key == "CARGO_MANIFEST_DIR"
            || key == "CARGO_MANIFEST_PATH"
            || key.as_encoded_bytes().starts_with(b"CARGO_PKG_")
        {
            cmd.env_remove(key);
        }
    }
    let mut paths = vec![env::current_dir().unwrap().join(".tools/bin")];
    if let Some(home) = env::var_os("HOME") {
        paths.push(PathBuf::from(home).join(".elan/bin"));
    }
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    cmd.env("PATH", env::join_paths(paths).unwrap());
    cmd
}

pub fn capture(cmd: &mut Command) -> Result<Output> {
    if stopped() {
        return Err("Stopped".into());
    }
    cmd.output()
        .map_err(|e| format!("{:?}: {e}", cmd.get_program()).into())
}

pub fn run(cmd: &mut Command) -> Result {
    if stopped() {
        return Err("Stopped".into());
    }
    let status = cmd
        .status()
        .map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if !status.success() {
        return Err(format!(
            "{:?} {:?} failed with {status}",
            cmd.get_program(),
            cmd.get_args()
        )
        .into());
    }
    Ok(())
}

pub fn output(cmd: &mut Command) -> Result<String> {
    let out = capture(cmd)?;
    if !out.status.success() {
        return Err(format!(
            "{:?}: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(out.stdout)?.trim_end().to_owned())
}

pub fn git(args: &[&str]) -> Result<String> {
    output(command("git").args(args))
}

pub fn cargo(args: &[&str]) -> Result {
    run(command("cargo").args(args))
}

// Invoking via cargo run would pass AC package metadata to nested Cargo
// builds and invalidate dependencies that track those environment variables.
pub fn ac() -> Result<String> {
    let build = output(command("cargo").args([
        "build",
        "--locked",
        "--quiet",
        "--bin",
        "ac",
        "--message-format=json-render-diagnostics",
    ]))?;
    let mut binary = None;
    for line in build.lines() {
        let artifact: serde_json::Value = serde_json::from_str(line)?;
        if artifact["reason"] == "compiler-artifact" && artifact["target"]["name"] == "ac" {
            binary = artifact["executable"].as_str().map(str::to_owned);
        }
    }
    binary.ok_or_else(|| "Cargo did not report the ac executable".into())
}

pub fn slot() -> Result<bool> {
    Ok(git(&["rev-parse", "--absolute-git-dir"])?
        != git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?)
}

pub fn clean_tree() -> Option<String> {
    if git(&["status", "--porcelain"]).ok()?.is_empty() {
        git(&["rev-parse", "HEAD^{tree}"]).ok()
    } else {
        None
    }
}
