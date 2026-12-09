// SPDX-License-Identifier: AGPL-3.0-only
// Test helpers may unwrap and panic: a failing test is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

const SKILL: &str = include_str!("../../../plugins/denkocut/skills/denkocut/SKILL.md");

fn denkocut() -> Command {
    Command::new(env!("CARGO_BIN_EXE_denkocut"))
}

fn stdout_of(args: &[&str]) -> String {
    let output = denkocut().args(args).output().expect("run denkocut");
    assert!(output.status.success(), "denkocut {args:?} failed");
    String::from_utf8(output.stdout).expect("utf-8 stdout")
}

fn mcp_instructions(config: &std::path::Path) -> Value {
    let mut child = denkocut()
        .env("DENKOCUT_CONFIG_DIR", config)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start denkocut mcp");
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" } },
    });
    let mut stdin = child.stdin.take().expect("stdin");
    writeln!(stdin, "{request}").expect("write request");
    drop(stdin);
    let output = child.wait_with_output().expect("wait for denkocut mcp");
    assert!(output.status.success());

    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let reply: Value =
        serde_json::from_str(stdout.lines().next().expect("a reply line")).expect("reply is JSON");
    reply["result"]["instructions"].clone()
}

fn settings_folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("denkocut-guide-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("settings folder");
    dir
}

#[test]
fn mcp_initialize_returns_the_guide_as_instructions() {
    let instructions = mcp_instructions(&settings_folder("plain"));
    assert_eq!(instructions, denkocut_engine::guide::for_tools());
    // The tools' schemas give each command's inputs, so the guide's column of
    // them is left out over MCP; `--help` keeps it.
    assert!(!instructions.as_str().unwrap().contains("Main inputs"));
    assert!(stdout_of(&["--help"]).contains("Main inputs"));
    assert!(SKILL.contains("Main inputs"));
}

#[test]
fn the_persons_editing_preferences_follow_the_guide_in_mcp_instructions() {
    let config = settings_folder("prefs");
    let saved = denkocut()
        .env("DENKOCUT_CONFIG_DIR", &config)
        .args([
            "--json",
            "editing-preferences",
            "--body",
            "- Keep pauses under half a second.",
        ])
        .output()
        .expect("save preferences");
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stdout)
    );
    let instructions = mcp_instructions(&config);
    let text = instructions.as_str().expect("instructions are text");
    assert!(text.starts_with(&denkocut_engine::guide::for_tools()));
    assert!(text.ends_with(
        "<editing-preferences>
- Keep pauses under half a second.
</editing-preferences>"
    ));
}

#[test]
fn long_help_shows_the_guide_and_short_help_does_not() {
    assert!(stdout_of(&["--help"]).contains("## Workflow"));
    assert!(!stdout_of(&["-h"]).contains("## Workflow"));
}
