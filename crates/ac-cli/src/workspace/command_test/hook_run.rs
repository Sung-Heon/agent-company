use crate::{delivery::OWN, server::Workspace};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
};

pub(crate) fn feed(command: &mut Command, event: &str) -> Child {
    let child = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = child.spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(event.as_bytes());
    child
}

pub(crate) fn said(child: Child) -> String {
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

pub(crate) fn hook(w: &Workspace, name: &str, more: Value) -> Child {
    hook_in(w, name, more, &w.directory.path().join("run"))
}

pub(crate) fn hook_in(w: &Workspace, name: &str, more: Value, runtime: &std::path::Path) -> Child {
    hook_for(w, name, more, runtime, "claude")
}

pub(crate) fn hook_for(
    w: &Workspace,
    name: &str,
    more: Value,
    runtime: &std::path::Path,
    engine: &str,
) -> Child {
    let mut event = json!({"hook_event_name":name,"session_id":OWN});
    let more = more.as_object().unwrap().clone();
    event.as_object_mut().unwrap().extend(more);
    let mut ac = Command::new(env!("CARGO_BIN_EXE_ac"));
    ac.args(["conversations", "context-hook", engine]);
    let bin = w.directory.path().join("hook-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let installed = bin.join("ac");
    if !installed.exists() {
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ac"), &installed).unwrap();
    }
    ac.env_clear().env("PATH", &bin);
    ac.env("XDG_RUNTIME_DIR", runtime);
    feed(ac.env("HOME", w.directory.path()), &event.to_string())
}

pub(crate) fn quiet(w: &Workspace, name: &str, more: Value, why: &str) {
    assert_eq!(said(hook(w, name, more)), "", "{why}");
}

pub(crate) fn warned(w: &Workspace, name: &str, more: Value, text: &str) {
    check_warning(hook(w, name, more), text);
}

pub(crate) fn check_warning(child: Child, text: &str) {
    let output: Value = serde_json::from_str(&said(child)).unwrap();
    assert!(
        output["systemMessage"]
            .as_str()
            .is_some_and(|message| message.contains(text)),
        "expected warning about {text}, got {output}"
    );
    let only_message = output["decision"].is_null() && output["hookSpecificOutput"].is_null();
    assert!(only_message, "warning outside a first Stop: {output}");
}
