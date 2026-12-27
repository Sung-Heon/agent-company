use super::phase::phase;
use super::platform;
use super::process::{Result, command, output, run};
use std::{env, fs, process::Command};

pub fn tools(action: &str, args: &[&str]) -> Result {
    run(command("cargo")
        .arg(action)
        .args([
            "--locked",
            "--manifest-path=tools/Cargo.toml",
            "--target-dir=target/xtask",
        ])
        .args(args))
}

pub fn helper(name: &str) -> Result {
    let launcher = name.starts_with("isolat");
    if launcher && !platform::launcher_supported(env::consts::OS) {
        return Err(format!("Unsupported launcher host {}", env::consts::OS).into());
    }
    if name == "isolated" {
        helper("test-output")?;
    }
    let tests = name == "isolation-tests";
    let source = format!("tools/{}.rs", if tests { "isolated" } else { name });
    let dest = format!("target/{name}");
    fs::create_dir_all("target")?;
    let mut inputs = vec![
        source.as_str(),
        "rust-toolchain.toml",
        "tools/isolated/portable.rs",
    ];
    if tests {
        inputs.extend([
            "tools/test-output.rs",
            "tools/isolated/tests.rs",
            "tools/isolated/portable_tests.rs",
        ]);
    }
    if let Ok(built) = fs::metadata(&dest).and_then(|m| m.modified())
        && inputs.iter().all(|p| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|m| m <= built)
        })
    {
        return Ok(());
    }
    run(command("rustc").args([
        "--edition=2024",
        "-Dwarnings",
        if tests { "--test" } else { "-O" },
        &source,
        "-o",
        &dest,
    ]))
}

pub fn isolation(hosted: bool) -> Result {
    helper("isolated")?;
    helper("isolation-tests")?;
    run(command("rustfmt").args([
        "--edition",
        "2024",
        "--check",
        "tools/isolated.rs",
        "tools/test-output.rs",
        "tools/landing-fixture.rs",
    ]))?;
    run(command("target/isolation-tests").arg("--test-threads=4"))?;
    if !cfg!(target_os = "linux") && !hosted {
        eprintln!(
            "Isolation proof deferred to Linux CI: bubblewrap read-only / and strace are unavailable on {}",
            env::consts::OS
        );
    }
    Ok(())
}

fn launcher(hosted: bool) -> Result<String> {
    if hosted && env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return Err("Direct test execution requires GitHub Actions".into());
    }
    helper("isolated")?;
    let path = env::current_dir()?.join("target/isolated");
    Ok(path.to_str().ok_or("Invalid checkout path")?.into())
}

pub fn suite(program: &str, hosted: bool) -> Result<Command> {
    let mut cmd = command(&launcher(hosted)?);
    cmd.arg(program);
    Ok(cmd)
}

pub fn rust_tests(args: &[&str]) -> Result {
    run(rust_suite(false, &[])?.args(args))
}

pub fn fixture() -> Result {
    phase("Landing test fixture build", || {
        tools("build", &["--bin", "landing-fixture"])
    })
}

pub fn rust_suite(hosted: bool, wrapper: &[&str]) -> Result<Command> {
    fixture()?;
    test_command(hosted, wrapper)
}

pub fn test_command(hosted: bool, wrapper: &[&str]) -> Result<Command> {
    let launcher = launcher(hosted)?;
    let mut cmd = command("cargo");
    cmd.args(["test", "--locked"]);
    let version = output(command("rustc").arg("-vV"))?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("No Rust host")?;
    let mut runner = vec![&*launcher];
    runner.extend_from_slice(wrapper);
    let runner = serde_json::to_string(&runner)?;
    for target in [host, "'cfg(all())'"] {
        cmd.args(["--config", &format!("target.{target}.runner={runner}")]);
    }
    let threads = env::var("RUST_TEST_THREADS").unwrap_or_else(|_| "6".into());
    cmd.env("RUST_TEST_THREADS", threads);
    Ok(cmd)
}
