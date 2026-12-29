use super::Result;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) const LABEL: &str = "dev.agent-company.workspace";

fn reject_control(name: &str, value: &str) -> Result<()> {
    if value.bytes().any(|b| matches!(b, b'\0' | b'\r' | b'\n')) {
        return Err(format!("{name} must not contain line breaks or NUL bytes").into());
    }
    Ok(())
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn service_path(raw: &str) -> Result<String> {
    reject_control("PATH", raw)?;
    let dirs: Vec<&str> = raw
        .split(':')
        .filter(|entry| entry.starts_with('/'))
        .collect();
    if dirs.is_empty() {
        return Err("PATH has no absolute directories for the launchd service".into());
    }
    Ok(dirs.join(":"))
}

fn required<'a>(all: &'a BTreeMap<String, String>, derived: &str, bare: &str) -> Result<&'a str> {
    let value = all
        .get(derived)
        .filter(|v| !v.is_empty())
        .or_else(|| all.get(bare).filter(|v| !v.is_empty()))
        .ok_or_else(|| {
            format!("MISSING KEY {derived} for launchd plist; run `ac workspace init`")
        })?;
    reject_control(derived, value)?;
    Ok(value.as_str())
}

pub(super) fn render(
    all: &BTreeMap<String, String>,
    home: &str,
    executable: &Path,
    raw_path: &str,
) -> Result<String> {
    if home.is_empty() || !Path::new(home).is_absolute() {
        return Err("HOME must be an absolute directory for the launchd plist".into());
    }
    reject_control("HOME", home)?;
    let exe = executable
        .to_str()
        .ok_or("Executable path must be valid UTF-8")?;
    reject_control("executable", exe)?;
    let store = required(all, "AC_STORE", "STORE")?;
    let assets = required(all, "AC_ASSETS", "ASSETS")?;
    let bind = required(all, "AC_BIND", "BIND")?;
    let origin = required(all, "AC_ORIGIN", "ORIGIN")?;
    let path = service_path(raw_path)?;

    let mut env = BTreeMap::new();
    env.insert("PATH", path);
    for (key, value) in all {
        if key.starts_with("AC_") && !value.is_empty() {
            reject_control(key, value)?;
            env.insert(key.as_str(), value.clone());
        }
    }

    let mut env_xml = String::new();
    for (key, value) in env {
        env_xml.push_str(&format!(
            "    <key>{}</key>\n    <string>{}</string>\n",
            xml_escape(key),
            xml_escape(&value)
        ));
    }

    let log = format!("{home}/Library/Logs/agent-company-workspace.log");
    Ok(format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n",
            "<dict>\n",
            "  <key>Label</key>\n",
            "  <string>{LABEL}</string>\n",
            "  <key>ProgramArguments</key>\n",
            "  <array>\n",
            "    <string>{exe}</string>\n",
            "    <string>workspace</string>\n",
            "    <string>serve</string>\n",
            "    <string>{store}</string>\n",
            "    <string>{assets}</string>\n",
            "    <string>{bind}</string>\n",
            "    <string>{origin}</string>\n",
            "  </array>\n",
            "  <key>RunAtLoad</key>\n",
            "  <true/>\n",
            "  <key>KeepAlive</key>\n",
            "  <dict>\n",
            "    <key>SuccessfulExit</key>\n",
            "    <false/>\n",
            "  </dict>\n",
            "  <key>ThrottleInterval</key>\n",
            "  <integer>3</integer>\n",
            "  <key>ProcessType</key>\n",
            "  <string>Standard</string>\n",
            "  <key>Umask</key>\n",
            "  <integer>63</integer>\n",
            "  <key>EnvironmentVariables</key>\n",
            "  <dict>\n",
            "{env_xml}",
            "  </dict>\n",
            "  <key>StandardOutPath</key>\n",
            "  <string>{log}</string>\n",
            "  <key>StandardErrorPath</key>\n",
            "  <string>{log}</string>\n",
            "</dict>\n",
            "</plist>\n",
        ),
        LABEL = LABEL,
        exe = xml_escape(exe),
        store = xml_escape(store),
        assets = xml_escape(assets),
        bind = xml_escape(bind),
        origin = xml_escape(origin),
        env_xml = env_xml,
        log = xml_escape(&log),
    ))
}

pub(super) fn resolve_executable(store: &str) -> Result<PathBuf> {
    let current = Path::new(store).join("runtime/current/ac");
    if current.is_file() {
        return Ok(current);
    }
    Ok(std::env::current_exe()?)
}

pub(super) fn print(path: &Path, all: &BTreeMap<String, String>) -> Result<()> {
    if !path.exists() {
        return Err(format!(
            "MISSING FILE {}: run `ac workspace init {}` before generating the launchd plist",
            path.display(),
            path.display()
        )
        .into());
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let raw_path = std::env::var("PATH").unwrap_or_default();
    let store = required(all, "AC_STORE", "STORE")?;
    let exe = resolve_executable(store)?;
    print!("{}", render(all, &home, &exe, &raw_path)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> BTreeMap<String, String> {
        [
            ("AC_STORE", "/var/tmp/ac-store"),
            ("AC_ASSETS", "/var/tmp/ac-assets"),
            ("AC_BIND", "127.0.0.1:4817"),
            ("AC_ORIGIN", "https://host1.tailnet.test"),
            ("AC_COMMANDER_LOGIN", "a@x"),
            ("AC_OVERLORD", "http://127.0.0.1:7378"),
            ("AC_OVERLORD_PAGE", "https://host1.tailnet.test:7377"),
            ("MACHINE", "host1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }

    #[test]
    fn renders_valid_plist_preserving_only_absolute_path_entries_and_escaping_xml() {
        let mut settings = sample();
        settings.insert("AC_EXTRA".into(), "a&b<c>\"'".into());
        let plist = render(
            &settings,
            "/var/tmp/operator",
            Path::new("/usr/local/bin/ac"),
            ".:relative:/opt/homebrew/bin::/usr/bin",
        )
        .unwrap();
        assert!(plist.contains("<string>dev.agent-company.workspace</string>"));
        assert!(plist.contains("<string>/usr/local/bin/ac</string>"));
        assert!(plist.contains("<string>127.0.0.1:4817</string>"));
        assert!(plist.contains("<string>https://host1.tailnet.test</string>"));
        assert!(plist.contains("<key>Umask</key>\n  <integer>63</integer>"));
        assert!(plist.contains("<key>PATH</key>\n    <string>/opt/homebrew/bin:/usr/bin</string>"));
        assert!(
            plist
                .contains("<key>AC_EXTRA</key>\n    <string>a&amp;b&lt;c&gt;&quot;&apos;</string>")
        );
        assert!(!plist.contains("<key>MACHINE</key>"));
        #[cfg(target_os = "macos")]
        {
            use std::io::Write;
            use std::process::{Command, Stdio};
            let mut child = Command::new("/usr/bin/plutil")
                .args(["-lint", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(plist.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "plutil failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn rejects_missing_keys_relative_path_and_line_breaks() {
        let mut missing = sample();
        missing.remove("AC_ORIGIN");
        assert!(
            render(
                &missing,
                "/var/tmp/operator",
                Path::new("/usr/bin/ac"),
                "/usr/bin"
            )
            .is_err()
        );

        let valid = sample();
        assert!(
            render(
                &valid,
                "/var/tmp/operator",
                Path::new("/usr/bin/ac"),
                ".:bin"
            )
            .is_err()
        );
        assert!(
            render(
                &valid,
                "/var/tmp/operator",
                Path::new("/usr/bin/ac"),
                "/usr/bin\n/bin"
            )
            .is_err()
        );
        assert!(render(&valid, "relative", Path::new("/usr/bin/ac"), "/usr/bin").is_err());
    }
}
