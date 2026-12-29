//! The spawned agent gets DenkoCut's tools and nothing else. Its only MCP
//! server is `denkocut --as agent:<slug> mcp`, and every built-in tool that
//! could run a command, read or write a file, or reach the web is switched
//! off with the flags each CLI documents (`claude_args`, `codex_args`). On
//! top of that, every event it prints is checked here before the web view
//! sees it: an offered or attempted tool that isn't DenkoCut's stops the
//! run at once (`claude_violation`, `codex_violation`).
//!
//! Programs run directly with an argument list, never through a shell: on
//! Windows an npm `.cmd` shim is skipped in favour of the program behind it.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody};

use denkocut_engine::agents::Area;

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };
const MAX_PROMPT: usize = 20_000;
/// A kept Claude Code session with no message for this long is closed; the
/// conversation's next message resumes it (`--resume`).
const SESSION_IDLE: Duration = Duration::from_secs(10 * 60);
/// At most this many kept Claude Code sessions (each is a process with its
/// MCP server); the one used longest ago is closed first.
const MAX_SESSIONS: usize = 4;
/// Longer event lines (a huge tool result) are dropped, not forwarded.
const MAX_LINE: usize = 8 * 1024 * 1024;
const STDERR_TAIL: usize = 2_000;
/// `--permission-prompts` arrived in Claude Code 2.1.259.
const CLAUDE_MIN: (u32, u32, u32) = (2, 1, 259);
/// Tools Claude Code may offer besides DenkoCut's: they only list or read
/// the connected MCP servers' resources (DenkoCut's alone) or load tool
/// definitions.
const CLAUDE_EXTRA_TOOLS: [&str; 3] = ["ListMcpResourcesTool", "ReadMcpResourceTool", "ToolSearch"];
/// Settings for every Claude Code run: no hooks from any settings file, no
/// claude.ai connectors (documented settings; `--settings` wins over
/// project and local settings).
const CLAUDE_SETTINGS: &str = r#"{"disableAllHooks":true,"disableClaudeAiConnectors":true}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Runtime {
    #[serde(alias = "claude-code")]
    Claude,
    Codex,
}

impl Runtime {
    fn name(self) -> &'static str {
        match self {
            Runtime::Claude => "Claude Code",
            Runtime::Codex => "Codex",
        }
    }
}

/// `lead` is a script, when it's Node running one.
#[derive(Debug, Clone)]
struct Program {
    path: PathBuf,
    lead: Vec<OsString>,
}

impl Program {
    fn direct(path: PathBuf) -> Self {
        Self {
            path,
            lead: Vec::new(),
        }
    }
}

/// On macOS and Linux it leads a process group of its own, so stopping it can
/// end everything it started (`Run::kill`).
fn hidden(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

/// A path without Windows' `\\?\` prefix, which other programs may not understand.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path,
    }
}

fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(PathBuf::from)
}

fn on_path(file: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path_var?)
        .map(|dir| dir.join(file))
        .find(|candidate| candidate.is_file())
}

fn first_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|c| c.is_file())
}

fn node(shim_dir: &Path, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let file = format!("node{EXE}");
    first_file([shim_dir.join(&file)]).or_else(|| on_path(&file, path_var))
}

fn npm_claude(shim_dir: &Path, path_var: Option<&OsStr>) -> Option<Program> {
    let package = shim_dir
        .join("node_modules")
        .join("@anthropic-ai")
        .join("claude-code");
    if let Some(binary) = first_file([package.join("bin").join("claude.exe")]) {
        return Some(Program::direct(binary));
    }
    let script = first_file([package.join("cli.js")])?;
    Some(Program {
        path: node(shim_dir, path_var)?,
        lead: vec![script.into_os_string()],
    })
}

/// The native binary in its platform package, found as its own launcher
/// (bin/codex.js) finds it.
fn npm_codex(shim_dir: &Path, path_var: Option<&OsStr>) -> Option<Program> {
    let (platform, triple) = if cfg!(target_arch = "aarch64") {
        ("codex-win32-arm64", "aarch64-pc-windows-msvc")
    } else {
        ("codex-win32-x64", "x86_64-pc-windows-msvc")
    };
    let scope = shim_dir.join("node_modules").join("@openai");
    let package = scope.join("codex");
    let vendored = |root: PathBuf| root.join("vendor").join(triple);
    let found = first_file([
        vendored(package.join("node_modules").join("@openai").join(platform))
            .join("bin")
            .join("codex.exe"),
        vendored(scope.join(platform)).join("bin").join("codex.exe"),
        vendored(package.clone()).join("bin").join("codex.exe"),
        vendored(package.clone()).join("codex").join("codex.exe"),
    ]);
    if let Some(binary) = found {
        return Some(Program::direct(binary));
    }
    let script = first_file([package.join("bin").join("codex.js")])?;
    Some(Program {
        path: node(shim_dir, path_var)?,
        lead: vec![script.into_os_string()],
    })
}

fn locate(runtime: Runtime) -> Option<Program> {
    let override_var = match runtime {
        Runtime::Claude => "DENKOCUT_CLAUDE",
        Runtime::Codex => "DENKOCUT_CODEX",
    };
    if let Some(value) = std::env::var_os(override_var) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(Program::direct(path));
        }
    }
    let path_var = std::env::var_os("PATH");
    locate_in(runtime, path_var.as_deref(), home().as_deref())
}

fn locate_in(runtime: Runtime, path_var: Option<&OsStr>, home: Option<&Path>) -> Option<Program> {
    let (name, usual): (&str, Vec<PathBuf>) = match runtime {
        // The native installer's folder, and the older local install's.
        Runtime::Claude => (
            "claude",
            home.map(|h| {
                vec![
                    h.join(".local").join("bin").join(format!("claude{EXE}")),
                    h.join(".claude").join("local").join(format!("claude{EXE}")),
                ]
            })
            .unwrap_or_default(),
        ),
        // Where OpenAI's own installers put it.
        Runtime::Codex => (
            "codex",
            home.map(|h| {
                if cfg!(windows) {
                    vec![h.join("AppData/Local/Programs/OpenAI/Codex/bin/codex.exe")]
                } else {
                    vec![h.join(".local").join("bin").join("codex")]
                }
            })
            .unwrap_or_default(),
        ),
    };
    // A GUI app on macOS gets a short PATH, so Homebrew's folders are tried too.
    let brew: Vec<PathBuf> = if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/opt/homebrew/bin").join(name),
            PathBuf::from("/usr/local/bin").join(name),
        ]
    } else {
        Vec::new()
    };
    if let Some(found) = on_path(&format!("{name}{EXE}"), path_var) {
        return Some(Program::direct(found));
    }
    if let Some(found) = first_file(usual.into_iter().chain(brew)) {
        return Some(Program::direct(found));
    }
    if cfg!(windows) {
        let shim = on_path(&format!("{name}.cmd"), path_var)?;
        let dir = shim.parent()?;
        return match runtime {
            Runtime::Claude => npm_claude(dir, path_var),
            Runtime::Codex => npm_codex(dir, path_var),
        };
    }
    None
}

/// Beside this app is where a packaged app's sidecar goes, and where
/// `cargo build` puts it in development.
fn denkocut_binary() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("DENKOCUT_BIN") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Ok(path);
        }
    }
    let file = format!("denkocut{EXE}");
    let me = std::env::current_exe().ok();
    let beside = me.as_deref().and_then(Path::parent).map(|d| d.join(&file));
    let mut candidates: Vec<PathBuf> = beside.into_iter().collect();
    // Only a development build looks above itself for the CLI cargo built: an
    // installed app's parent folders (a drive's root) may be written by others.
    if cfg!(debug_assertions) {
        let above = me.as_deref().and_then(Path::parent).map(Path::ancestors);
        for dir in above.into_iter().flatten() {
            for profile in ["debug", "release"] {
                candidates.push(dir.join("target").join(profile).join(&file));
            }
        }
    }
    first_file(candidates)
        .or_else(|| on_path(&file, std::env::var_os("PATH").as_deref()))
        .map(|p| plain(std::fs::canonicalize(&p).unwrap_or(p)))
        .ok_or_else(|| {
            "DenkoCut's command-line tool (denkocut) isn't beside the app, so the agent would have no tools. In development, run cargo build first.".to_string()
        })
}

#[derive(Debug, Serialize)]
pub struct Detection {
    found: bool,
    version: Option<String>,
    /// Only what a documented, non-spending command says; null when it can't tell.
    signed_in: Option<bool>,
    /// Found, new enough and signed in (or it couldn't tell).
    ready: bool,
    path: Option<String>,
    message: String,
}

fn quick(program: &Program, args: &[&str], timeout: Duration) -> Option<(Option<i32>, String)> {
    let mut child = hidden(&program.path)
        .args(&program.lead)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let collect = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let out = collect(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = collect(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    }?;
    let text = format!(
        "{}\n{}",
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default()
    );
    Some((status.code(), text))
}

fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let token = text.split_whitespace().find(|t| t.contains('.'))?;
    let token = token.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = token
        .split(|c: char| !c.is_ascii_digit())
        .map(|p| p.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

/// `claude auth status` (documented: JSON, exit 0 when logged in, 1 when not, `authMethod` "none" when not).
fn claude_signed_in(status: Option<(Option<i32>, String)>) -> Option<bool> {
    let (code, text) = status?;
    match code {
        Some(1) => Some(false),
        Some(0) => {
            let method = text
                .find('{')
                .and_then(|start| serde_json::from_str::<Value>(text[start..].trim()).ok())
                .and_then(|v| {
                    v.get("authMethod")
                        .and_then(Value::as_str)
                        .map(String::from)
                });
            Some(method.as_deref() != Some("none"))
        }
        _ => None,
    }
}

/// `codex login status` ("Show login status"; its wording and exit code aren't documented, so only clear answers count).
fn codex_signed_in(status: Option<(Option<i32>, String)>) -> Option<bool> {
    let (code, text) = status?;
    if text.contains("Not logged in") {
        Some(false)
    } else if code == Some(0) && text.contains("Logged in") {
        Some(true)
    } else {
        None
    }
}

fn detect(runtime: Runtime) -> Detection {
    let name = runtime.name();
    let Some(program) = locate(runtime) else {
        return Detection {
            found: false,
            version: None,
            signed_in: None,
            ready: false,
            path: None,
            message: format!("{name} isn't on this computer."),
        };
    };
    let timeout = Duration::from_secs(15);
    let version = quick(&program, &["--version"], timeout).and_then(|(_, text)| {
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(String::from)
    });
    let too_old = runtime == Runtime::Claude
        && version
            .as_deref()
            .and_then(parse_version)
            .is_some_and(|v| v < CLAUDE_MIN);
    let signed_in = match runtime {
        Runtime::Claude => {
            claude_signed_in(quick(&program, &["auth", "status", "--json"], timeout))
        }
        Runtime::Codex => codex_signed_in(quick(&program, &["login", "status"], timeout)),
    };
    let login = match runtime {
        Runtime::Claude => "Run claude in a terminal and sign in",
        Runtime::Codex => "Run codex login in a terminal",
    };
    let message = if too_old {
        format!("This {name} is too old for Chat here. Run claude update, then try again.")
    } else {
        match signed_in {
            Some(true) => format!("Found {name} on this computer, signed in."),
            Some(false) => format!("Found {name} on this computer, but it isn't signed in. {login}, then try again."),
            None => format!("Found {name} on this computer. If it isn't signed in, the first message will say so."),
        }
    };
    Detection {
        found: true,
        version,
        ready: !too_old && signed_in != Some(false),
        signed_in,
        path: Some(program.path.display().to_string()),
        message,
    }
}

#[tauri::command]
pub async fn cli_agent_detect(runtime: Runtime) -> Result<Detection, String> {
    tauri::async_runtime::spawn_blocking(move || detect(runtime))
        .await
        .map_err(|e| e.to_string())
}

/// `default` is the one it runs when no model is given.
#[derive(Debug, Serialize, PartialEq)]
pub struct CliModel {
    id: String,
    name: String,
    description: String,
    default: bool,
}

/// Aliases that run the same model (`resolvedModel`) are shown once (the
/// first name wins), and the `default` entry is put first.
fn claude_models(answer: &Value) -> Vec<CliModel> {
    let listed = answer["response"]["response"]["models"].as_array();
    let mut models: Vec<CliModel> = Vec::new();
    let mut default_id = None;
    for entry in listed.into_iter().flatten() {
        let Some(id) = entry["resolvedModel"].as_str().filter(|id| valid_model(id)) else {
            continue;
        };
        if entry["value"] == "default" {
            default_id.get_or_insert_with(|| id.to_string());
            continue;
        }
        if models.iter().any(|m| m.id == id) {
            continue;
        }
        models.push(CliModel {
            id: id.to_string(),
            name: entry["displayName"].as_str().unwrap_or(id).to_string(),
            description: entry["description"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            default: false,
        });
    }
    if let Some(id) = default_id {
        match models.iter().position(|m| m.id == id) {
            Some(at) => {
                let mut model = models.remove(at);
                model.default = true;
                models.insert(0, model);
            }
            None => models.insert(
                0,
                CliModel {
                    name: id.clone(),
                    id,
                    description: String::new(),
                    default: true,
                },
            ),
        }
    }
    models
}

fn codex_app_models(answer: &Value) -> Vec<CliModel> {
    answer["result"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["hidden"] != true)
        .filter_map(|m| {
            let id = m["id"]
                .as_str()
                .or(m["model"].as_str())
                .filter(|id| valid_model(id))?;
            Some(CliModel {
                id: id.to_string(),
                name: m["displayName"].as_str().unwrap_or(id).to_string(),
                description: m["description"].as_str().unwrap_or_default().to_string(),
                default: m["isDefault"] == true,
            })
        })
        .collect()
}

fn ask(
    program: &Program,
    args: &[&str],
    lines: &[Value],
    answer: impl Fn(&Value) -> bool,
    timeout: Duration,
) -> Option<Value> {
    let mut child = hidden(&program.path)
        .args(&program.lead)
        .args(args)
        .current_dir(std::env::temp_dir())
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (send, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
                if send.send(value).is_err() {
                    break;
                }
            }
        }
    });
    let mut stdin = child.stdin.take();
    let mut found = None;
    if let Some(pipe) = stdin.as_mut() {
        for line in lines {
            if pipe.write_all(format!("{line}\n").as_bytes()).is_err() {
                break;
            }
        }
        let _ = pipe.flush();
        let deadline = Instant::now() + timeout;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match received.recv_timeout(left) {
                Ok(value) if answer(&value) => {
                    found = Some(value);
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// Only those its own picker lists, lower `priority` first.
fn codex_models(text: &str) -> Vec<CliModel> {
    let Some(start) = text.find('{') else {
        return Vec::new();
    };
    let Some(Ok(catalog)) = serde_json::Deserializer::from_str(&text[start..])
        .into_iter::<Value>()
        .next()
    else {
        return Vec::new();
    };
    let mut listed: Vec<(i64, CliModel)> = catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let id = m["slug"].as_str().filter(|id| valid_model(id))?;
            let model = CliModel {
                id: id.to_string(),
                name: m["display_name"].as_str().unwrap_or(id).to_string(),
                description: m["description"].as_str().unwrap_or_default().to_string(),
                default: false,
            };
            Some((m["priority"].as_i64().unwrap_or(i64::MAX), model))
        })
        .collect();
    listed.sort_by_key(|(priority, _)| *priority);
    listed.into_iter().map(|(_, model)| model).collect()
}

/// Neither starts a turn or spends anything: Claude Code answers an
/// `initialize` control request in stream-json mode (with `--restricted`, as
/// runs are, so the default is the one a run without `--model` gets); Codex
/// answers `model/list` on its app server, or, if that can't, its catalog
/// (`codex debug models`, no default marked).
#[tauri::command]
pub async fn cli_agent_models(runtime: Runtime) -> Result<Vec<CliModel>, String> {
    tauri::async_runtime::spawn_blocking(move || models_of(runtime))
        .await
        .map_err(|e| e.to_string())?
}

fn models_of(runtime: Runtime) -> Result<Vec<CliModel>, String> {
    {
        let program =
            locate(runtime).ok_or_else(|| format!("{} isn't on this computer.", runtime.name()))?;
        let timeout = Duration::from_secs(15);
        Ok(match runtime {
            Runtime::Claude => ask(
                &program,
                &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--restricted"],
                &[json!({ "type": "control_request", "request_id": "models", "request": { "subtype": "initialize" } })],
                |v| v["type"] == "control_response" && v["response"]["request_id"] == "models",
                timeout,
            )
            .map(|answer| claude_models(&answer))
            .unwrap_or_default(),
            Runtime::Codex => {
                let listed = ask(
                    &program,
                    &["app-server", "--listen", "stdio://"],
                    &[
                        json!({ "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "denkocut", "title": "DenkoCut", "version": env!("CARGO_PKG_VERSION") } } }),
                        json!({ "method": "initialized" }),
                        json!({ "id": 2, "method": "model/list", "params": { "limit": 100, "includeHidden": false } }),
                    ],
                    |v| v["id"] == 2,
                    timeout,
                )
                .map(|answer| codex_app_models(&answer))
                .unwrap_or_default();
                if listed.is_empty() {
                    quick(&program, &["debug", "models"], timeout)
                        .map(|(_, text)| codex_models(&text))
                        .unwrap_or_default()
                } else {
                    listed
                }
            }
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct CliRunRequest {
    runtime: Runtime,
    project: String,
    agent_slug: String,
    prompt: String,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    conversation: Option<String>,
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    area: Area,
}

/// `Small`: only pause and filler-word cuts are applied as the agent makes them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Review,
    Small,
    All,
}

fn server_args(slug: &str, mode: Mode, area: Area) -> Vec<String> {
    let mut args = vec!["--as".to_string(), format!("agent:{slug}")];
    match mode {
        Mode::Review => {}
        Mode::Small => args.extend(["--auto-apply".into(), "small".into()]),
        Mode::All => args.extend(["--auto-apply".into(), "all".into()]),
    }
    args.push("mcp".into());
    if let (false, Value::String(name)) = (area == Area::Everything, json!(area)) {
        args.extend(["--area".to_string(), name]);
    }
    args
}

#[derive(Debug)]
struct Plan {
    runtime: Runtime,
    args: Vec<OsString>,
    /// The message, on stdin: closed after it for a one-off run (`start`),
    /// kept open for a kept session (`run_in_session`). None gives the CLI
    /// no stdin at all.
    stdin: Option<String>,
    cwd: PathBuf,
    envs: Vec<(OsString, OsString)>,
}

/// An agent's slug as the engine makes them: letters, digits, `-` and `_`.
fn valid_slug(slug: &str) -> bool {
    let mut chars = slug.chars();
    slug.chars().count() <= 64
        && chars.next().is_some_and(char::is_alphanumeric)
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
}

fn valid_session(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

fn valid_model(model: &str) -> bool {
    (1..=100).contains(&model.len())
        && !model.starts_with('-')
        && model.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/' | '[' | ']' | '@')
        })
}

fn project_folder(project: &str) -> Result<PathBuf, String> {
    let folder = std::fs::canonicalize(project)
        .map_err(|_| format!("{project} isn't a folder this app can open."))?;
    if !folder.join(".denkocut").join("project.json").is_file() {
        return Err(format!("{project} isn't a DenkoCut project."));
    }
    Ok(plain(folder))
}

fn instructions(slug: &str, project: &Path, mode: Mode, area: Area) -> String {
    let project = project.display();
    let changes = match mode {
        Mode::All => "Your changes are applied as you make them, and the person can undo any of them in the Changes panel, so don't ask them to approve or apply anything. Give each change a short, concrete reason.",
        Mode::Small => "Cuts of long pauses and filler words are applied as you make them; every other change waits for the person's review in the Changes panel. Give each change a short, concrete reason, and leave applying the others to the person unless they ask you to apply.",
        Mode::Review => "Every change is a proposal the person reviews in the Changes panel; give each one a short, concrete reason, and leave applying them to the person unless they ask you to apply.",
    };
    let done = match mode {
        Mode::Review => "what you proposed",
        _ => "what you changed, and anything they may want to undo or that still waits for review",
    };
    let area = match area {
        Area::Everything => String::new(),
        area => format!(
            "You work on {} only: the engine turns away changes outside it, and other agents or the person handle those. ",
            area.label()
        ),
    };
    format!(
        "You are agent:{slug}, an editing agent working inside DenkoCut's agent column on the video project in {project}. \
Use only the denkocut tools, and pass project=\"{project}\" to every one that takes a project. \
How DenkoCut works is in the denkocut server's instructions. \
{area}{changes} \
A message may start with the video's notes (its brief and the person's standing instructions, which every agent follows) what others changed since your last message, and which clips are still being transcribed: follow the notes, and work from the edit as it is now. \
When the person gives the brief or an instruction meant for the whole video, add it to the notes with the notes tool. \
The conversation's first message brings DenkoCut's tastes for your work: follow them as the agent guide says, and when they're no longer in view, read them again with the skill tool. \
When you're done, say in two or three plain sentences {done}. Don't use markdown headings or tables."
    )
}

/// As the built-in agent gets them (`agentInstructions` in agent.ts). They go
/// at the start of a new conversation's first message, read from stdin:
/// together they're longer than a Windows command line, so they can't be an
/// option.
fn tastes(project: &Path, area: Area) -> String {
    use denkocut_engine::skills;
    let opened = denkocut_engine::project::Project::open(project).ok();
    let places = skills::Places {
        personal: skills::personal_folder().unwrap_or_default(),
        project: opened.as_ref(),
    };
    let mut out = String::new();
    let mut others = Vec::new();
    for (name, label) in [
        ("editing-taste", "editing taste"),
        ("broll-taste", "B-roll taste"),
        ("color-taste", "colour taste"),
        ("caption-taste", "caption taste"),
        ("sound-taste", "sound taste"),
    ] {
        if !area.tastes().contains(&name) {
            others.push(format!("`{name}`"));
            continue;
        }
        let Some(body) = skills::show(&places, name).ok().and_then(|s| s.body) else {
            continue;
        };
        out.push_str(&format!(
            "DenkoCut's {label} follows: the `{name}` skill, already loaded, so don't fetch it with `skill`. Do read the parts its steps name (`skill` with action show, name {name} and part).\n\n{body}\n\n---\n\n"
        ));
    }
    if !others.is_empty() {
        out.push_str(&format!(
            "DenkoCut's other tastes ({}) are for other areas: read one with `skill` (action show) if a change of yours needs it.\n\n---\n\n",
            others.join(", ")
        ));
    }
    out
}

/// JSON's string escapes are valid TOML basic-string escapes.
fn toml_string(text: &str) -> String {
    Value::String(text.to_string()).to_string()
}

fn user_line(text: &str) -> String {
    let message = json!({
        "type": "user",
        "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
    });
    format!("{message}\n")
}

fn claude_args(
    slug: &str,
    project: &Path,
    denkocut: &Path,
    session: Option<&str>,
    model: Option<&str>,
    mode: Mode,
    area: Area,
) -> Vec<OsString> {
    let mcp = json!({ "mcpServers": { "denkocut": {
        "type": "stdio",
        "command": denkocut.display().to_string(),
        "args": server_args(slug, mode, area),
    } } })
    .to_string();
    let mut args: Vec<OsString> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--mcp-config",
        &mcp,
        "--strict-mcp-config",
        // No built-in tools at all: no shell, no file tools, no web.
        "--tools",
        "",
        "--allowedTools",
        "mcp__denkocut",
        // Anything not allowed above is denied, never asked about.
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        // No settings file is read (the person's, the project's or local),
        // no code-running tools even if a setting named them, and no
        // bypassing permissions; --settings below still applies.
        "--restricted",
        "--settings",
        CLAUDE_SETTINGS,
        "--disable-slash-commands",
        // Instead of Claude Code's own (coding) prompt; the agent guide
        // still comes as the MCP server's instructions.
        "--system-prompt",
        &instructions(slug, project, mode, area),
    ]
    .iter()
    .map(OsString::from)
    .collect();
    if let Some(model) = model {
        args.extend(["--model", model].map(OsString::from));
    }
    if let Some(session) = session {
        args.extend(["--resume", session].map(OsString::from));
    }
    args
}

fn codex_args(
    slug: &str,
    project: &Path,
    denkocut: &Path,
    session: Option<&str>,
    model: Option<&str>,
    mode: Mode,
    area: Area,
) -> Vec<OsString> {
    let server_args = json!(server_args(slug, mode, area)).to_string();
    let config = [
        "approval_policy=\"never\"".to_string(),
        // No shell, no image viewer, no connectors, no hooks, no web search.
        "features.shell_tool=false".to_string(),
        "features.unified_exec=false".to_string(),
        "features.view_image=false".to_string(),
        "features.apps=false".to_string(),
        "features.hooks=false".to_string(),
        "features.image_generation=false".to_string(),
        "web_search=\"disabled\"".to_string(),
        format!(
            "mcp_servers.denkocut.command={}",
            toml_string(&denkocut.display().to_string())
        ),
        format!("mcp_servers.denkocut.args={server_args}"),
        "mcp_servers.denkocut.required=true".to_string(),
        // DenkoCut's tools run without asking (nobody could answer in exec
        // mode): every change they make can be undone in Changes.
        "mcp_servers.denkocut.default_tools_approval_mode=\"approve\"".to_string(),
        format!(
            "developer_instructions={}",
            toml_string(&instructions(slug, project, mode, area))
        ),
    ];
    let mut args: Vec<OsString> = [
        "exec",
        "--json",
        "--skip-git-repo-check",
        // The person's config.toml (its MCP servers, sandbox and approval
        // settings) and execpolicy rules aren't loaded; their login still is.
        "--ignore-user-config",
        "--ignore-rules",
        "--sandbox",
        "read-only",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push("--cd".into());
    args.push(project.as_os_str().to_os_string());
    for value in config {
        args.push("-c".into());
        args.push(value.into());
    }
    if let Some(model) = model {
        args.extend(["--model", model].map(OsString::from));
    }
    // Options go before `resume`, as the docs say.
    if let Some(session) = session {
        args.extend(["resume", session].map(OsString::from));
    }
    // The message is read from stdin.
    args.push("-".into());
    args
}

fn plan(request: &CliRunRequest, denkocut: &Path) -> Result<Plan, String> {
    let prompt = request.prompt.trim();
    if prompt.is_empty() {
        return Err("Write a message first.".into());
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(format!(
            "That message is too long to send. Keep it under {MAX_PROMPT} characters."
        ));
    }
    if !valid_slug(&request.agent_slug) {
        return Err(format!("{} isn't a valid agent name.", request.agent_slug));
    }
    let session = request.session_id.as_deref().filter(|s| !s.is_empty());
    if let Some(session) = session {
        if !valid_session(session) {
            return Err("That conversation can't be resumed: its session id isn't valid.".into());
        }
    }
    let model = request.model.as_deref().filter(|m| !m.is_empty());
    if let Some(model) = model {
        if !valid_model(model) {
            return Err(format!("{model} isn't a model name."));
        }
    }
    let cwd = project_folder(&request.project)?;
    let slug = request.agent_slug.as_str();
    // A resumed conversation already has the tastes in its first message.
    let message = match session {
        None => format!("{}{prompt}", tastes(&cwd, request.area)),
        Some(_) => prompt.to_string(),
    };
    let (args, stdin) = match request.runtime {
        Runtime::Claude => (
            claude_args(
                slug,
                &cwd,
                denkocut,
                session,
                model,
                request.mode,
                request.area,
            ),
            Some(user_line(&message)),
        ),
        Runtime::Codex => (
            codex_args(
                slug,
                &cwd,
                denkocut,
                session,
                model,
                request.mode,
                request.area,
            ),
            Some(message),
        ),
    };
    Ok(Plan {
        runtime: request.runtime,
        args,
        stdin,
        cwd,
        envs: Vec::new(),
    })
}

fn claude_tool_allowed(name: &str) -> bool {
    name.starts_with("mcp__denkocut__") || CLAUDE_EXTRA_TOOLS.contains(&name)
}

fn list(names: &[&str]) -> String {
    let shown: Vec<&str> = names.iter().take(6).copied().collect();
    let more = names.len().saturating_sub(shown.len());
    if more > 0 {
        format!("{} and {more} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// Why this Claude Code event must stop the run, if it must: it offers or
/// uses a tool that isn't DenkoCut's, or connects another MCP server.
fn claude_violation(event: &Value) -> Option<String> {
    let kind = event.get("type").and_then(Value::as_str)?;
    match kind {
        "system" if event.get("subtype").and_then(Value::as_str) == Some("init") => {
            let tools: Vec<&str> = event
                .get("tools")
                .and_then(Value::as_array)
                .map(|t| t.iter().filter_map(Value::as_str).filter(|n| !claude_tool_allowed(n)).collect())
                .unwrap_or_default();
            if !tools.is_empty() {
                return Some(format!(
                    "Claude Code offered tools besides DenkoCut's ({}), so it was stopped before it did anything.",
                    list(&tools)
                ));
            }
            let servers: Vec<&str> = event
                .get("mcp_servers")
                .and_then(Value::as_array)
                .map(|s| {
                    s.iter()
                        .filter_map(|s| s.get("name").and_then(Value::as_str))
                        .filter(|n| *n != "denkocut")
                        .collect()
                })
                .unwrap_or_default();
            if !servers.is_empty() {
                return Some(format!(
                    "Claude Code connected to other tool servers ({}), so it was stopped before it did anything.",
                    list(&servers)
                ));
            }
            None
        }
        "assistant" => event
            .pointer("/message/content")
            .and_then(Value::as_array)?
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            .filter_map(|b| b.get("name").and_then(Value::as_str))
            .find(|n| !claude_tool_allowed(n))
            .map(|n| format!("Claude Code tried to use {n}, which isn't one of DenkoCut's tools, so it was stopped.")),
        "stream_event" => {
            let block = event.pointer("/event/content_block")?;
            let name = block.get("name").and_then(Value::as_str)?;
            let tool = matches!(
                block.get("type").and_then(Value::as_str),
                Some("tool_use" | "server_tool_use" | "mcp_tool_use")
            );
            (tool && !claude_tool_allowed(name)).then(|| {
                format!("Claude Code tried to use {name}, which isn't one of DenkoCut's tools, so it was stopped.")
            })
        }
        _ => None,
    }
}

/// Why this Codex event must stop the run, if it must.
fn codex_violation(event: &Value) -> Option<String> {
    let kind = event.get("type").and_then(Value::as_str)?;
    if !kind.starts_with("item.") {
        return None;
    }
    let item = event.get("item")?;
    let what = match item.get("type").and_then(Value::as_str).unwrap_or("") {
        "agent_message" | "reasoning" | "todo_list" | "error" => return None,
        "mcp_tool_call" => {
            let server = item.get("server").and_then(Value::as_str).unwrap_or("");
            if server == "denkocut" {
                return None;
            }
            format!("use the tool server {server}")
        }
        "command_execution" => "run a command".to_string(),
        "file_change" => "change files".to_string(),
        "web_search" => "search the web".to_string(),
        "collab_tool_call" => "start another agent".to_string(),
        "tool_call" => match item.get("tool").and_then(Value::as_str) {
            // Sandboxed; every DenkoCut tool it calls also arrives as an mcp_tool_call.
            Some("exec" | "wait") => return None,
            tool => format!("use {}", tool.unwrap_or("a tool")),
        },
        other => format!("use {other}"),
    };
    Some(format!(
        "Codex tried to {what}, which Chat here doesn't allow, so it was stopped."
    ))
}

type Sink = Arc<dyn Fn(Value) + Send + Sync>;

struct Run {
    child: Mutex<Child>,
    pid: u32,
    /// The person stopped it (as opposed to the check above, or it finishing).
    stopped: AtomicBool,
}

impl Run {
    fn kill(&self) {
        #[cfg(windows)]
        {
            // taskkill from System32, by full path, to end the whole tree.
            let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            let taskkill = PathBuf::from(system).join("System32").join("taskkill.exe");
            let _ = hidden(&taskkill)
                .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(unix)]
        {
            // It leads its own process group (`hidden`): end the whole group.
            let _ = Command::new("/bin/kill")
                .args(["-KILL", &format!("-{}", self.pid)])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }

    fn wait(&self, timeout: Duration) -> Option<i32> {
        let started = Instant::now();
        loop {
            let status = match self.child.lock() {
                Ok(mut child) => child.try_wait(),
                Err(_) => return None,
            };
            match status {
                Ok(Some(status)) => return status.code(),
                Ok(None) => {
                    if started.elapsed() > timeout {
                        self.kill();
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return None,
            }
        }
    }
}

impl Run {
    fn alive(&self) -> bool {
        self.child
            .lock()
            .map(|mut child| matches!(child.try_wait(), Ok(None)))
            .unwrap_or(false)
    }
}

/// Kept so a conversation doesn't start Claude Code, its MCP server and its
/// prompt cache again for every message. Its events go to the channel of the
/// message being answered, whose run ends (an `exit` event with `kept: true`)
/// once every message written has its `result`.
struct Session {
    run_id: u32,
    run: Arc<Run>,
    stdin: Mutex<Option<ChildStdin>>,
    sink: Mutex<Sink>,
    /// Messages written whose turn hasn't ended yet.
    pending: AtomicUsize,
    model: Option<String>,
    mode: Mode,
    area: Area,
    last_used: Mutex<Instant>,
}

impl Session {
    fn send(&self, line: &str) -> Result<(), String> {
        let mut stdin = self
            .stdin
            .lock()
            .map_err(|_| "The agent's session is damaged. Stop it and try again.".to_string())?;
        let pipe = stdin
            .as_mut()
            .ok_or_else(|| "Claude Code stopped taking messages.".to_string())?;
        pipe.write_all(line.as_bytes())
            .and_then(|()| pipe.flush())
            .map_err(|e| format!("Couldn't give Claude Code the message: {e}"))
    }

    /// Claude Code finishes what it's doing and exits.
    fn close(&self) {
        if let Ok(mut stdin) = self.stdin.lock() {
            stdin.take();
        }
    }

    fn busy(&self) -> bool {
        self.pending.load(Ordering::SeqCst) > 0
    }

    fn touch(&self) {
        if let Ok(mut at) = self.last_used.lock() {
            *at = Instant::now();
        }
    }
}

#[derive(Default)]
pub struct CliRuns {
    next: AtomicU32,
    runs: Arc<Mutex<HashMap<u32, Arc<Run>>>>,
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
}

impl CliRuns {
    fn stop(&self, id: u32) {
        let run = self
            .runs
            .lock()
            .ok()
            .and_then(|runs| runs.get(&id).cloned());
        if let Some(run) = run {
            run.stopped.store(true, Ordering::SeqCst);
            run.kill();
        }
    }

    fn tidy_sessions(&self) {
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        let now = Instant::now();
        let last = |s: &Session| s.last_used.lock().map(|t| *t).unwrap_or(now);
        sessions.retain(|_, s| {
            let keep = s.busy() || now.duration_since(last(s)) < SESSION_IDLE;
            if !keep {
                s.close();
            }
            keep
        });
        while sessions.len() >= MAX_SESSIONS {
            let oldest = sessions
                .iter()
                .filter(|(_, s)| !s.busy())
                .min_by_key(|(_, s)| last(s))
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else { break };
            if let Some(s) = sessions.remove(&key) {
                s.close();
            }
        }
    }

    pub fn stop_all(&self) {
        let runs: Vec<Arc<Run>> = match self.runs.lock() {
            Ok(runs) => runs.values().cloned().collect(),
            Err(_) => return,
        };
        for run in runs {
            run.stopped.store(true, Ordering::SeqCst);
            run.kill();
        }
    }
}

fn stderr_tail(mut pipe: impl Read) -> String {
    let mut kept: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    while let Ok(n) = pipe.read(&mut chunk) {
        if n == 0 {
            break;
        }
        kept.extend_from_slice(&chunk[..n]);
        if kept.len() > 4 * STDERR_TAIL * 4 {
            kept.drain(..kept.len() - 4 * STDERR_TAIL);
        }
    }
    let text = String::from_utf8_lossy(&kept);
    let chars: Vec<char> = text.trim().chars().collect();
    chars[chars.len().saturating_sub(STDERR_TAIL)..]
        .iter()
        .collect()
}

fn start(runs: &CliRuns, program: &Program, plan: Plan, sink: Sink) -> Result<u32, String> {
    let name = plan.runtime.name();
    let mut command = hidden(&program.path);
    command
        .args(&program.lead)
        .args(&plan.args)
        .current_dir(&plan.cwd)
        // Inside a Claude Code session (DenkoCut started from one), these
        // would make the child think it's nested.
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .envs(
            plan.envs
                .iter()
                .map(|(k, v)| (k.as_os_str(), v.as_os_str())),
        )
        .stdin(if plan.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Couldn't start {name}: {e}"))?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let run = Arc::new(Run {
        pid: child.id(),
        child: Mutex::new(child),
        stopped: AtomicBool::new(false),
    });
    let id = runs.next.fetch_add(1, Ordering::Relaxed) + 1;
    runs.runs
        .lock()
        .map_err(|_| "The list of agent runs is damaged. Restart DenkoCut.".to_string())?
        .insert(id, Arc::clone(&run));

    if let (Some(mut pipe), Some(text)) = (stdin, plan.stdin) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
            // Dropping the pipe closes it, which ends the message.
        });
    }
    let tail = std::thread::spawn(move || stderr.map(stderr_tail).unwrap_or_default());
    let all = Arc::clone(&runs.runs);
    let runtime = plan.runtime;
    std::thread::spawn(move || {
        let blocked = pass_events(stdout, runtime, &run, |message| sink(message));
        let code = run.wait(Duration::from_secs(10));
        let stderr = tail.join().unwrap_or_default();
        if let Ok(mut all) = all.lock() {
            all.remove(&id);
        }
        let stopped = run.stopped.load(Ordering::SeqCst);
        let failed = code != Some(0) && !stopped && !blocked;
        sink(json!({
            "type": "exit",
            "code": code,
            "stopped": stopped,
            "blocked": blocked,
            "stderr": if failed { stderr } else { String::new() },
        }));
    });
    Ok(id)
}

/// An event that offers or uses a tool that isn't DenkoCut's stops the run
/// and is passed on as `{"type":"blocked"}`, and nothing after it is.
fn pass_events(
    stdout: Option<ChildStdout>,
    runtime: Runtime,
    run: &Run,
    mut pass: impl FnMut(Value),
) -> bool {
    let mut blocked = false;
    let Some(stdout) = stdout else {
        return false;
    };
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if blocked || line.len() > MAX_LINE {
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(line.trim_ascii()) else {
            continue;
        };
        if !event.is_object() {
            continue;
        }
        let violation = match runtime {
            Runtime::Claude => claude_violation(&event),
            Runtime::Codex => codex_violation(&event),
        };
        if let Some(message) = violation {
            blocked = true;
            run.kill();
            pass(json!({ "type": "blocked", "message": message }));
            continue;
        }
        pass(json!({ "type": "event", "event": event }));
    }
    blocked
}

fn start_session(
    runs: &CliRuns,
    program: &Program,
    plan: Plan,
    key: String,
    (model, mode, area): (Option<String>, Mode, Area),
    sink: Sink,
) -> Result<Arc<Session>, String> {
    let name = plan.runtime.name();
    let mut command = hidden(&program.path);
    command
        .args(&program.lead)
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .envs(
            plan.envs
                .iter()
                .map(|(k, v)| (k.as_os_str(), v.as_os_str())),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Couldn't start {name}: {e}"))?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let run = Arc::new(Run {
        pid: child.id(),
        child: Mutex::new(child),
        stopped: AtomicBool::new(false),
    });
    let id = runs.next.fetch_add(1, Ordering::Relaxed) + 1;
    let damaged = || "The list of agent runs is damaged. Restart DenkoCut.".to_string();
    runs.runs
        .lock()
        .map_err(|_| damaged())?
        .insert(id, Arc::clone(&run));
    let session = Arc::new(Session {
        run_id: id,
        run: Arc::clone(&run),
        stdin: Mutex::new(stdin),
        sink: Mutex::new(sink),
        pending: AtomicUsize::new(0),
        model,
        mode,
        area,
        last_used: Mutex::new(Instant::now()),
    });
    runs.sessions
        .lock()
        .map_err(|_| damaged())?
        .insert(key.clone(), Arc::clone(&session));

    let tail = std::thread::spawn(move || stderr.map(stderr_tail).unwrap_or_default());
    let (all_runs, all_sessions) = (Arc::clone(&runs.runs), Arc::clone(&runs.sessions));
    let kept = Arc::clone(&session);
    std::thread::spawn(move || {
        let to_current = |message: Value| {
            if let Ok(sink) = kept.sink.lock() {
                sink(message);
            }
        };
        // Claude Code reports what the process has cost so far; each run
        // gets its own turn's share.
        let mut cost_so_far = 0.0;
        let blocked = pass_events(stdout, plan.runtime, &run, |mut message| {
            let ends_turn = message["event"]["type"] == "result";
            if let Some(total) = message["event"]["total_cost_usd"].as_f64() {
                message["event"]["total_cost_usd"] = json!((total - cost_so_far).max(0.0));
                cost_so_far = total;
            }
            to_current(message);
            if !ends_turn {
                return;
            }
            let left = kept
                .pending
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                    Some(n.saturating_sub(1))
                })
                .map(|n| n.saturating_sub(1))
                .unwrap_or(0);
            if left == 0 {
                kept.touch();
                to_current(json!({
                    "type": "exit", "code": 0, "stopped": false, "blocked": false, "stderr": "", "kept": true,
                }));
            }
        });
        let code = run.wait(Duration::from_secs(10));
        let stderr = tail.join().unwrap_or_default();
        if let Ok(mut all) = all_runs.lock() {
            all.remove(&id);
        }
        if let Ok(mut all) = all_sessions.lock() {
            if all.get(&key).is_some_and(|s| Arc::ptr_eq(s, &kept)) {
                all.remove(&key);
            }
        }
        // Only a message still being answered needs its run ended.
        if kept.busy() || blocked {
            let stopped = run.stopped.load(Ordering::SeqCst);
            let failed = code != Some(0) && !stopped && !blocked;
            to_current(json!({
                "type": "exit",
                "code": code,
                "stopped": stopped,
                "blocked": blocked,
                "stderr": if failed { stderr } else { String::new() },
            }));
        }
    });
    Ok(session)
}

/// Starts a session (resuming the conversation's, if it has one) when there's
/// none, it ended, or the model, mode or area changed.
fn run_in_session(
    runs: &CliRuns,
    program: &Program,
    mut plan: Plan,
    key: String,
    (model, mode, area): (Option<String>, Mode, Area),
    sink: Sink,
) -> Result<u32, String> {
    let line = plan
        .stdin
        .take()
        .ok_or_else(|| "Write a message first.".to_string())?;
    runs.tidy_sessions();
    let kept = runs
        .sessions
        .lock()
        .ok()
        .and_then(|sessions| sessions.get(&key).cloned());
    if let Some(session) = kept {
        let usable = session.model == model
            && session.mode == mode
            && session.area == area
            && session.run.alive();
        if usable && session.busy() {
            return Err(
                "Claude Code is still working on the last message. Wait for it, or stop it first."
                    .into(),
            );
        }
        if usable {
            if let Ok(mut current) = session.sink.lock() {
                *current = Arc::clone(&sink);
            }
            session.pending.fetch_add(1, Ordering::SeqCst);
            if session.send(&line).is_ok() {
                session.touch();
                return Ok(session.run_id);
            }
            session.pending.fetch_sub(1, Ordering::SeqCst);
        }
        session.close();
        if let Ok(mut sessions) = runs.sessions.lock() {
            sessions.remove(&key);
        }
    }
    let session = start_session(runs, program, plan, key, (model, mode, area), sink)?;
    session.pending.fetch_add(1, Ordering::SeqCst);
    if let Err(e) = session.send(&line) {
        session.run.kill();
        return Err(e);
    }
    Ok(session.run_id)
}

/// Claude Code is kept running per conversation (`run_in_session`); Codex
/// runs once per message.
#[tauri::command]
pub async fn cli_agent_run(
    runs: tauri::State<'_, CliRuns>,
    request: CliRunRequest,
    on_event: Channel,
) -> Result<u32, String> {
    let program = locate(request.runtime).ok_or_else(|| {
        format!(
            "{} isn't on this computer any more. Install it, then try again.",
            request.runtime.name()
        )
    })?;
    let denkocut = denkocut_binary()?;
    let plan = plan(&request, &denkocut)?;
    let sink: Sink = Arc::new(move |event: Value| {
        let _ = on_event.send(InvokeResponseBody::Json(event.to_string()));
    });
    let conversation = request.conversation.as_deref().filter(|c| !c.is_empty());
    match (request.runtime, conversation) {
        (Runtime::Claude, Some(conversation)) => {
            let key = format!(
                "{}\n{}\n{conversation}",
                plan.cwd.display(),
                request.agent_slug
            );
            let setup = (request.model.clone(), request.mode, request.area);
            run_in_session(&runs, &program, plan, key, setup, sink)
        }
        _ => start(&runs, &program, plan, sink),
    }
}

/// The steering message is answered next, and the run ends once both are.
/// False when the run isn't a kept session at work.
#[tauri::command]
pub fn cli_agent_steer(
    runs: tauri::State<'_, CliRuns>,
    run_id: u32,
    prompt: String,
) -> Result<bool, String> {
    steer(&runs, run_id, &prompt)
}

fn steer(runs: &CliRuns, run_id: u32, prompt: &str) -> Result<bool, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("Write a message first.".into());
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(format!(
            "That message is too long to send. Keep it under {MAX_PROMPT} characters."
        ));
    }
    let session = runs
        .sessions
        .lock()
        .ok()
        .and_then(|sessions| sessions.values().find(|s| s.run_id == run_id).cloned());
    let Some(session) = session else {
        return Ok(false);
    };
    // Counted only while a turn is open, in one step with the turn ending,
    // so a message can't slip in after its run has ended.
    let working = session
        .pending
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n > 0).then_some(n + 1)
        })
        .is_ok();
    if !working {
        return Ok(false);
    }
    if let Err(e) = session.send(&user_line(prompt)) {
        session.pending.fetch_sub(1, Ordering::SeqCst);
        return Err(e);
    }
    session.touch();
    Ok(true)
}

/// Its exit event still arrives.
#[tauri::command]
pub fn cli_agent_stop(runs: tauri::State<'_, CliRuns>, run_id: u32) {
    runs.stop(run_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const CLAUDE_EVENTS: &str = include_str!("../../src/agent/cli-fixtures/claude.jsonl");
    const CODEX_EVENTS: &str = include_str!("../../src/agent/cli-fixtures/codex.jsonl");
    const SESSION: &str = "3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11";

    fn project(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("denkocut-cli-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".denkocut")).unwrap();
        std::fs::write(dir.join(".denkocut").join("project.json"), "{}").unwrap();
        dir
    }

    fn request(runtime: Runtime, project: &Path) -> CliRunRequest {
        CliRunRequest {
            runtime,
            project: project.display().to_string(),
            agent_slug: "broll".into(),
            prompt: "Make the cold open shorter".into(),
            session_id: None,
            model: None,
            conversation: None,
            mode: Mode::Review,
            area: Area::Everything,
        }
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let i = args.iter().position(|a| a == flag)?;
        args.get(i + 1).map(String::as_str)
    }

    fn denkocut() -> PathBuf {
        PathBuf::from(r"C:\DenkoCut\denkocut.exe")
    }

    #[test]
    fn claude_gets_only_denkocuts_tools_and_no_way_to_ask_for_more() {
        let dir = project("claude-args");
        let plan = plan(&request(Runtime::Claude, &dir), &denkocut()).unwrap();
        let args = strings(&plan.args);
        assert_eq!(&args[..3], ["-p", "--input-format", "stream-json"]);
        assert_eq!(after(&args, "--output-format"), Some("stream-json"));
        assert!(args.contains(&"--verbose".into()));
        assert!(args.contains(&"--include-partial-messages".into()));
        assert_eq!(after(&args, "--tools"), Some(""));
        assert_eq!(after(&args, "--allowedTools"), Some("mcp__denkocut"));
        assert_eq!(after(&args, "--permission-mode"), Some("dontAsk"));
        assert_eq!(after(&args, "--permission-prompts"), Some("none"));
        assert!(args.contains(&"--restricted".into()));
        assert!(args.contains(&"--strict-mcp-config".into()));
        let settings: Value = serde_json::from_str(after(&args, "--settings").unwrap()).unwrap();
        assert_eq!(settings["disableAllHooks"], true);
        assert_eq!(settings["disableClaudeAiConnectors"], true);
        for forbidden in [
            "bypassPermissions",
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "--add-dir",
        ] {
            assert!(!args.iter().any(|a| a == forbidden), "{forbidden}");
        }
        let mcp: Value = serde_json::from_str(after(&args, "--mcp-config").unwrap()).unwrap();
        let servers = mcp["mcpServers"].as_object().unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(
            servers["denkocut"]["command"],
            denkocut().display().to_string()
        );
        assert_eq!(
            servers["denkocut"]["args"],
            json!(["--as", "agent:broll", "mcp"])
        );
        assert!(after(&args, "--system-prompt")
            .unwrap()
            .contains("agent:broll"));
        assert!(!args.contains(&"--resume".into()));
        assert!(!args.iter().any(|a| a.contains("cold open")));
        let line: Value = serde_json::from_str(plan.stdin.as_deref().unwrap()).unwrap();
        let text = line["message"]["content"][0]["text"].as_str().unwrap();
        assert!(text.ends_with("\n\nMake the cold open shorter"));
        assert_eq!(plan.cwd, plain(std::fs::canonicalize(&dir).unwrap()));
    }

    #[test]
    fn a_new_conversation_starts_with_both_tastes_and_a_resumed_one_doesnt() {
        let dir = project("tastes");
        for runtime in [Runtime::Claude, Runtime::Codex] {
            let first = plan(&request(runtime, &dir), &denkocut()).unwrap();
            let first = first.stdin.unwrap();
            assert!(first.contains("the `editing-taste` skill, already loaded"));
            assert!(first.contains("the `broll-taste` skill, already loaded"));
            assert!(first.contains("# B-roll taste"));
            assert!(first.contains("the `color-taste` skill, already loaded"));
            assert!(first.contains("# Colour taste"));
            assert!(first.contains("the `caption-taste` skill, already loaded"));
            assert!(first.contains("# Caption taste"));
            assert!(first.contains("the `sound-taste` skill, already loaded"));
            assert!(first.contains("# Sound taste"));
            let mut later = request(runtime, &dir);
            later.session_id = Some(SESSION.into());
            let later = plan(&later, &denkocut()).unwrap().stdin.unwrap();
            assert!(!later.contains("taste"));
            assert!(later.contains("Make the cold open shorter"));
        }
    }

    #[test]
    fn an_agent_for_one_area_gets_its_commands_and_tastes_and_is_told_its_area() {
        let dir = project("area");
        for runtime in [Runtime::Claude, Runtime::Codex] {
            let mut req = request(runtime, &dir);
            req.area = Area::Captions;
            let plan = plan(&req, &denkocut()).unwrap();
            let args = strings(&plan.args).join(" ");
            assert!(
                args.contains(r#""agent:broll","mcp","--area","captions""#),
                "{args}"
            );
            assert!(args.contains("You work on captions only"));
            let first = plan.stdin.unwrap();
            assert!(first.contains("the `editing-taste` skill, already loaded"));
            assert!(first.contains("# Caption taste"));
            assert!(!first.contains("# B-roll taste"));
            assert!(!first.contains("# Colour taste"));
            assert!(!first.contains("# Sound taste"));
            assert!(first.contains("other tastes (`broll-taste`, `color-taste`, `sound-taste`)"));
        }
        let plan = plan(&request(Runtime::Claude, &dir), &denkocut()).unwrap();
        let args = strings(&plan.args).join(" ");
        assert!(!args.contains("--area") && !args.contains("You work on"));
        assert!(!plan.stdin.unwrap().contains("other tastes"));
    }

    #[test]
    fn a_message_that_looks_like_an_option_stays_the_message() {
        let dir = project("dash");
        let mut req = request(Runtime::Claude, &dir);
        req.prompt = "--dangerously-skip-permissions".into();
        let plan = plan(&req, &denkocut()).unwrap();
        assert!(!strings(&plan.args)
            .iter()
            .any(|a| a.contains("dangerously")));
        let line: Value = serde_json::from_str(plan.stdin.as_deref().unwrap()).unwrap();
        assert!(line["message"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .ends_with(
                "

--dangerously-skip-permissions"
            ));
    }

    #[test]
    fn resuming_passes_the_session_id() {
        let dir = project("resume");
        let mut req = request(Runtime::Claude, &dir);
        req.session_id = Some(SESSION.into());
        req.model = Some("opus".into());
        let args = strings(&plan(&req, &denkocut()).unwrap().args);
        assert_eq!(after(&args, "--resume"), Some(SESSION));
        assert_eq!(after(&args, "--model"), Some("opus"));

        let mut req = request(Runtime::Codex, &dir);
        req.session_id = Some("0199a213-81c0-7800-8aa1-bbab2a035a53".into());
        let args = strings(&plan(&req, &denkocut()).unwrap().args);
        let n = args.len();
        assert_eq!(
            &args[n - 3..],
            ["resume", "0199a213-81c0-7800-8aa1-bbab2a035a53", "-"]
        );
        assert!(args[..n - 3].iter().all(|a| a != "resume"));
    }

    #[test]
    fn an_agent_that_may_apply_gets_a_server_that_applies_and_is_told_so() {
        let dir = project("mode-all");
        for runtime in [Runtime::Claude, Runtime::Codex] {
            let mut req = request(runtime, &dir);
            req.mode = Mode::All;
            let args = strings(&plan(&req, &denkocut()).unwrap().args).join(" ");
            assert!(
                args.contains(r#""--as","agent:broll","--auto-apply","all","mcp""#),
                "{args}"
            );
            assert!(args.contains("can undo any of them"), "{args}");
        }
        let mut req = request(Runtime::Claude, &dir);
        req.mode = Mode::Small;
        let args = strings(&plan(&req, &denkocut()).unwrap().args).join(" ");
        assert!(args.contains(r#""--auto-apply","small""#), "{args}");
    }

    #[test]
    fn codex_runs_read_only_without_a_shell_and_with_only_denkocuts_server() {
        let dir = project("codex-args");
        let plan = plan(&request(Runtime::Codex, &dir), &denkocut()).unwrap();
        let args = strings(&plan.args);
        assert_eq!(&args[..2], ["exec", "--json"]);
        assert_eq!(after(&args, "--sandbox"), Some("read-only"));
        assert_eq!(
            after(&args, "--cd"),
            Some(plan.cwd.display().to_string().as_str())
        );
        for flag in [
            "--skip-git-repo-check",
            "--ignore-user-config",
            "--ignore-rules",
        ] {
            assert!(args.contains(&flag.into()), "{flag}");
        }
        let config: Vec<&str> = args
            .iter()
            .enumerate()
            .filter(|(i, _)| *i > 0 && args[i - 1] == "-c")
            .map(|(_, a)| a.as_str())
            .collect();
        for expected in [
            "approval_policy=\"never\"",
            "features.shell_tool=false",
            "features.image_generation=false",
            "web_search=\"disabled\"",
            "mcp_servers.denkocut.args=[\"--as\",\"agent:broll\",\"mcp\"]",
            "mcp_servers.denkocut.required=true",
        ] {
            assert!(config.contains(&expected), "{expected}");
        }
        let command = config
            .iter()
            .find_map(|c| c.strip_prefix("mcp_servers.denkocut.command="))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<String>(command).unwrap(),
            denkocut().display().to_string()
        );
        assert!(config
            .iter()
            .filter(|c| c.starts_with("mcp_servers."))
            .all(|c| c.starts_with("mcp_servers.denkocut.")));
        assert!(!args
            .iter()
            .any(|a| a.contains("danger") || a.contains("bypass") || a == "--approve-for-me"));
        assert_eq!(args.last().map(String::as_str), Some("-"));
        assert!(plan.stdin.unwrap().ends_with(
            "

Make the cold open shorter"
        ));
    }

    #[test]
    fn bad_requests_are_refused_before_anything_runs() {
        let dir = project("bad");
        type Change = fn(&mut CliRunRequest);
        let cases: Vec<(Change, &str)> = vec![
            (|r| r.prompt = "   ".into(), "Write a message"),
            (|r| r.prompt = "x".repeat(MAX_PROMPT + 1), "too long"),
            (|r| r.agent_slug = "--as".into(), "valid agent name"),
            (|r| r.agent_slug = "b roll".into(), "valid agent name"),
            (|r| r.session_id = Some("--continue".into()), "session id"),
            (|r| r.model = Some("--bare".into()), "model name"),
            (|r| r.model = Some("opus 5".into()), "model name"),
            (|r| r.project = r"Z:\nowhere\at-all".into(), "can open"),
        ];
        for (change, message) in cases {
            let mut req = request(Runtime::Claude, &dir);
            change(&mut req);
            let error = plan(&req, &denkocut()).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
        let plain_folder =
            std::env::temp_dir().join(format!("denkocut-cli-plain-{}", std::process::id()));
        std::fs::create_dir_all(&plain_folder).unwrap();
        let mut req = request(Runtime::Codex, &dir);
        req.project = plain_folder.display().to_string();
        assert!(plan(&req, &denkocut())
            .unwrap_err()
            .contains("isn't a DenkoCut project"));
    }

    fn events(text: &str) -> Vec<Value> {
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn recorded_sessions_pass_the_check() {
        for e in events(CLAUDE_EVENTS) {
            assert_eq!(claude_violation(&e), None, "{e}");
        }
        for e in events(CODEX_EVENTS) {
            assert_eq!(codex_violation(&e), None, "{e}");
        }
    }

    #[test]
    fn codex_may_call_denkocuts_tools_from_a_script() {
        for item in [
            json!({"id":"item_1","type":"tool_call","tool":"exec"}),
            json!({"id":"item_2","type":"mcp_tool_call","server":"denkocut","tool":"status","status":"in_progress"}),
            json!({"id":"item_3","type":"tool_call","tool":"wait"}),
        ] {
            let event = json!({"type":"item.started","item":item});
            assert_eq!(codex_violation(&event), None, "{event}");
        }
    }

    #[test]
    fn any_other_tool_stops_the_run() {
        let init = json!({"type":"system","subtype":"init","session_id":SESSION,"tools":["Bash","Read","mcp__denkocut__cut","ToolSearch"],"mcp_servers":[{"name":"denkocut","status":"connected"}]});
        assert!(claude_violation(&init).unwrap().contains("Bash, Read"));
        let other_server = json!({"type":"system","subtype":"init","tools":["mcp__denkocut__cut"],"mcp_servers":[{"name":"denkocut","status":"connected"},{"name":"claude.ai Gmail","status":"connected"}]});
        assert!(claude_violation(&other_server)
            .unwrap()
            .contains("claude.ai Gmail"));
        let used = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"mcp__gmail__send","input":{}}]}});
        assert!(claude_violation(&used)
            .unwrap()
            .contains("mcp__gmail__send"));
        let streamed = json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"Bash","input":{}}}});
        assert!(claude_violation(&streamed).unwrap().contains("Bash"));
        // A server whose name only starts like DenkoCut's isn't DenkoCut's.
        assert!(!claude_tool_allowed("mcp__denkocutx__cut"));

        for (item, words) in [
            (
                json!({"id":"i","type":"command_execution","command":"bash -lc ls","status":"in_progress"}),
                "run a command",
            ),
            (
                json!({"id":"i","type":"file_change","changes":[],"status":"completed"}),
                "change files",
            ),
            (
                json!({"id":"i","type":"web_search","query":"x"}),
                "search the web",
            ),
            (
                json!({"id":"i","type":"mcp_tool_call","server":"github","tool":"x","status":"in_progress"}),
                "github",
            ),
            (json!({"id":"i","type":"something_new"}), "something_new"),
            (
                json!({"id":"i","type":"tool_call","tool":"image_gen"}),
                "image_gen",
            ),
            (json!({"id":"i","type":"tool_call"}), "a tool"),
        ] {
            let event = json!({"type":"item.started","item":item});
            assert!(codex_violation(&event).unwrap().contains(words), "{event}");
        }
    }

    #[test]
    fn versions_and_sign_in_answers_are_read_carefully() {
        assert_eq!(parse_version("2.1.332 (Claude Code)"), Some((2, 1, 332)));
        assert_eq!(parse_version("codex-cli 0.155.1"), Some((0, 155, 1)));
        assert!(parse_version("2.1.200 (Claude Code)").unwrap() < CLAUDE_MIN);
        let auth = |code, text: &str| Some((Some(code), text.to_string()));
        assert_eq!(
            claude_signed_in(auth(0, "{\"authMethod\":\"claude.ai\"}\n")),
            Some(true)
        );
        assert_eq!(
            claude_signed_in(auth(0, "{\"authMethod\":\"none\"}")),
            Some(false)
        );
        assert_eq!(
            claude_signed_in(auth(1, "{\"authMethod\":\"none\"}")),
            Some(false)
        );
        assert_eq!(claude_signed_in(auth(2, "error: unknown command")), None);
        assert_eq!(claude_signed_in(None), None);
        assert_eq!(
            codex_signed_in(auth(0, "Logged in using ChatGPT")),
            Some(true)
        );
        assert_eq!(codex_signed_in(auth(1, "Not logged in")), Some(false));
        assert_eq!(codex_signed_in(auth(0, "something else")), None);
    }

    #[test]
    fn npm_installs_on_windows_run_the_program_behind_the_shim() {
        let dir = std::env::temp_dir().join(format!("denkocut-cli-npm-{}", std::process::id()));
        let triple = if cfg!(target_arch = "aarch64") {
            "aarch64-pc-windows-msvc"
        } else {
            "x86_64-pc-windows-msvc"
        };
        let platform = if cfg!(target_arch = "aarch64") {
            "codex-win32-arm64"
        } else {
            "codex-win32-x64"
        };
        let binary = dir
            .join("node_modules/@openai/codex/node_modules/@openai")
            .join(platform)
            .join("vendor")
            .join(triple)
            .join("bin")
            .join("codex.exe");
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::write(&binary, "").unwrap();
        let found = npm_codex(&dir, None).unwrap();
        assert_eq!(found.path, binary);
        assert!(found.lead.is_empty());

        // Only the launcher script: Node runs it.
        let script_only = dir.join("script-only");
        let script = script_only.join("node_modules/@openai/codex/bin/codex.js");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "").unwrap();
        std::fs::write(script_only.join(format!("node{EXE}")), "").unwrap();
        let found = npm_codex(&script_only, None).unwrap();
        assert_eq!(found.path, script_only.join(format!("node{EXE}")));
        assert_eq!(found.lead.len(), 1);
        assert_eq!(Path::new(&found.lead[0]), script.as_path());
    }

    #[test]
    fn codex_is_found_where_its_own_installer_puts_it_before_path_knows() {
        let home =
            std::env::temp_dir().join(format!("denkocut-cli-codex-home-{}", std::process::id()));
        let bin = if cfg!(windows) {
            home.join("AppData/Local/Programs/OpenAI/Codex/bin")
        } else {
            home.join(".local/bin")
        };
        std::fs::create_dir_all(&bin).unwrap();
        let binary = bin.join(format!("codex{EXE}"));
        std::fs::write(&binary, "").unwrap();
        let found = locate_in(Runtime::Codex, None, Some(&home)).unwrap();
        assert_eq!(found.path, binary);
        assert!(found.lead.is_empty());
        std::fs::remove_dir_all(&home).unwrap();
    }

    fn fake() -> Option<Program> {
        let node = on_path(&format!("node{EXE}"), std::env::var_os("PATH").as_deref())?;
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/fake-agent-cli.mjs");
        Some(Program {
            path: node,
            lead: vec![script.into_os_string()],
        })
    }

    struct Fake {
        events: mpsc::Receiver<Value>,
        id: u32,
        record: PathBuf,
    }

    fn run_fake(
        runs: &CliRuns,
        name: &str,
        runtime: Runtime,
        lines: &str,
        extra: &[(&str, &str)],
    ) -> Option<Fake> {
        let Some(program) = fake() else {
            eprintln!("node isn't on PATH; skipping the fake CLI run");
            return None;
        };
        let dir = project(name);
        let events_file = dir.join("events.jsonl");
        std::fs::write(&events_file, lines).unwrap();
        let record = dir.join("record.json");
        let _ = std::fs::remove_file(&record);
        let mut plan = plan(&request(runtime, &dir), &denkocut()).unwrap();
        plan.envs
            .push(("FAKE_CLI_EVENTS".into(), events_file.into_os_string()));
        plan.envs
            .push(("FAKE_CLI_RECORD".into(), record.clone().into_os_string()));
        for (k, v) in extra {
            plan.envs.push((OsString::from(k), OsString::from(v)));
        }
        let (send, events) = mpsc::channel();
        let send = Mutex::new(send);
        let sink: Sink = Arc::new(move |v| {
            if let Ok(s) = send.lock() {
                let _ = s.send(v);
            }
        });
        let id = start(runs, &program, plan, sink).unwrap();
        Some(Fake { events, id, record })
    }

    fn until_exit(fake: &Fake) -> (Vec<Value>, Value) {
        let mut seen = Vec::new();
        loop {
            let event = fake
                .events
                .recv_timeout(Duration::from_secs(20))
                .expect("the run never ended");
            if event["type"] == "exit" {
                return (seen, event);
            }
            seen.push(event);
        }
    }

    #[test]
    fn a_run_streams_every_event_then_its_exit() {
        let runs = CliRuns::default();
        let Some(fake) = run_fake(&runs, "stream", Runtime::Claude, CLAUDE_EVENTS, &[]) else {
            return;
        };
        let (seen, exit) = until_exit(&fake);
        let expected = events(CLAUDE_EVENTS);
        assert_eq!(seen.len(), expected.len());
        for (got, want) in seen.iter().zip(&expected) {
            assert_eq!(got["type"], "event");
            assert_eq!(&got["event"], want);
        }
        assert_eq!(exit["code"], 0);
        assert_eq!(exit["stopped"], false);
        assert_eq!(exit["stderr"], "");
        assert!(runs.runs.lock().unwrap().is_empty());

        let record: Value = serde_json::from_slice(&std::fs::read(&fake.record).unwrap()).unwrap();
        assert_eq!(record["args"][0], "-p");
        assert_eq!(record["args"][1], "--input-format");
        let line: Value = serde_json::from_str(record["stdin"].as_str().unwrap()).unwrap();
        assert!(line["message"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .ends_with(
                "

Make the cold open shorter"
            ));
        assert_eq!(record["claudecode"], Value::Null);
        let cwd = PathBuf::from(record["cwd"].as_str().unwrap());
        assert_eq!(
            std::fs::canonicalize(cwd).unwrap(),
            std::fs::canonicalize(project("stream")).unwrap()
        );
    }

    #[test]
    fn codex_reads_the_message_from_stdin() {
        let runs = CliRuns::default();
        let Some(fake) = run_fake(&runs, "codex-run", Runtime::Codex, CODEX_EVENTS, &[]) else {
            return;
        };
        let (seen, exit) = until_exit(&fake);
        assert_eq!(seen.len(), events(CODEX_EVENTS).len());
        assert_eq!(exit["code"], 0);
        let record: Value = serde_json::from_slice(&std::fs::read(&fake.record).unwrap()).unwrap();
        assert!(record["stdin"].as_str().unwrap().ends_with(
            "

Make the cold open shorter"
        ));
        assert_eq!(record["args"].as_array().unwrap().last().unwrap(), "-");
    }

    fn session_message(
        runs: &CliRuns,
        program: &Program,
        dir: &Path,
        prompt: &str,
    ) -> (u32, mpsc::Receiver<Value>) {
        let mut req = request(Runtime::Claude, dir);
        req.prompt = prompt.into();
        req.conversation = Some("c1".into());
        // As the app does: after the first message, the session's id comes too.
        if dir.join("record.json").is_file() {
            req.session_id = Some(SESSION.into());
        }
        let mut plan = plan(&req, &denkocut()).unwrap();
        plan.envs.push(("FAKE_CLI_SESSION".into(), "1".into()));
        plan.envs.push((
            "FAKE_CLI_EVENTS".into(),
            dir.join("events.jsonl").into_os_string(),
        ));
        plan.envs.push((
            "FAKE_CLI_RECORD".into(),
            dir.join("record.json").into_os_string(),
        ));
        let (send, received) = mpsc::channel();
        let send = Mutex::new(send);
        let sink: Sink = Arc::new(move |v| {
            if let Ok(s) = send.lock() {
                let _ = s.send(v);
            }
        });
        let id = run_in_session(
            runs,
            program,
            plan,
            "kept".into(),
            (None, Mode::Review, Area::Everything),
            sink,
        )
        .unwrap();
        (id, received)
    }

    fn exit_of(received: &mpsc::Receiver<Value>) -> (Vec<Value>, Value) {
        let mut seen = Vec::new();
        loop {
            let message = received
                .recv_timeout(Duration::from_secs(20))
                .expect("the run never ended");
            if message["type"] == "exit" {
                return (seen, message);
            }
            seen.push(message);
        }
    }

    fn close_sessions(runs: &CliRuns) {
        runs.sessions
            .lock()
            .unwrap()
            .values()
            .for_each(|s| s.close());
        let started = Instant::now();
        while !runs.runs.lock().unwrap().is_empty() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "it never exited"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(runs.sessions.lock().unwrap().is_empty());
    }

    #[test]
    fn a_kept_session_answers_each_message_in_one_process() {
        let Some(program) = fake() else {
            return;
        };
        let dir = project("kept");
        std::fs::write(dir.join("events.jsonl"), CLAUDE_EVENTS).unwrap();
        let runs = CliRuns::default();
        let (first, received) =
            session_message(&runs, &program, &dir, "Make the cold open shorter");
        let (seen, exit) = exit_of(&received);
        assert_eq!(seen.len(), events(CLAUDE_EVENTS).len());
        assert_eq!(
            (exit["code"].clone(), exit["kept"].clone()),
            (json!(0), json!(true))
        );

        let cost = |seen: &[Value]| {
            seen.iter()
                .find(|m| m["event"]["type"] == "result")
                .and_then(|m| m["event"]["total_cost_usd"].as_f64())
        };
        assert_eq!(cost(&seen), Some(0.0123));

        let (second, received) = session_message(&runs, &program, &dir, "Now tighten the ending");
        assert_eq!(first, second, "the same process answers");
        let (seen, exit) = exit_of(&received);
        assert_eq!(exit["kept"], true);
        // The process's running total didn't grow, so this turn cost nothing more.
        assert_eq!(cost(&seen), Some(0.0));
        let record: Value =
            serde_json::from_slice(&std::fs::read(dir.join("record.json")).unwrap()).unwrap();
        let messages = record["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(
            messages[1]["message"]["content"][0]["text"],
            "Now tighten the ending"
        );
        close_sessions(&runs);
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn steering_a_working_session_answers_both_before_the_run_ends() {
        let Some(program) = fake() else {
            return;
        };
        let dir = project("steer");
        std::fs::write(dir.join("events.jsonl"), CLAUDE_EVENTS).unwrap();
        let runs = CliRuns::default();
        let (id, received) = session_message(&runs, &program, &dir, "Make the cold open shorter");
        assert!(steer(&runs, id, "Keep the joke at the start").unwrap());
        let (seen, exit) = exit_of(&received);
        let results = seen
            .iter()
            .filter(|m| m["event"]["type"] == "result")
            .count();
        assert_eq!((results, exit["kept"].clone()), (2, json!(true)));
        assert!(!steer(&runs, id, "And the ending").unwrap());
        assert!(!steer(&runs, 999, "Nobody's run").unwrap());
        close_sessions(&runs);
    }

    /// The real Claude Code, on the person's login (so it's ignored unless
    /// asked for). `cargo test -p denkocut-desktop --lib real_claude -- --ignored`
    #[test]
    #[ignore]
    fn real_claude_code_answers_two_messages_in_one_session() {
        let program = locate(Runtime::Claude).expect("Claude Code isn't installed");
        let denkocut = denkocut_binary().expect("build the CLI first (cargo build)");
        let dir = std::env::temp_dir().join("denkocut-real-claude");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(hidden(&denkocut)
            .arg("init")
            .arg(&dir)
            .status()
            .unwrap()
            .success());
        let runs = CliRuns::default();
        let ask = |prompt: &str| {
            let mut req = request(Runtime::Claude, &dir);
            req.prompt = prompt.into();
            req.conversation = Some("c1".into());
            req.model = Some("haiku".into());
            let plan = plan(&req, &denkocut).unwrap();
            let (send, received) = mpsc::channel();
            let send = Mutex::new(send);
            let sink: Sink = Arc::new(move |v| {
                if let Ok(s) = send.lock() {
                    let _ = s.send(v);
                }
            });
            let id = run_in_session(
                &runs,
                &program,
                plan,
                "real".into(),
                (Some("haiku".into()), Mode::Review, Area::Everything),
                sink,
            )
            .unwrap();
            let mut tools = Vec::new();
            loop {
                let m = received
                    .recv_timeout(Duration::from_secs(180))
                    .expect("no answer");
                for block in m["event"]["message"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if block["type"] == "tool_use" {
                        tools.push(block["name"].as_str().unwrap_or("").to_string());
                    }
                }
                if m["type"] == "result" || m["event"]["type"] == "result" {
                    eprintln!("result: {}", m["event"]["result"]);
                }
                if m["type"] == "exit" {
                    assert_eq!(m["code"], 0, "{m}");
                    return (id, tools);
                }
            }
        };
        let (first, tools) =
            ask("Call the status tool once, then reply with just the project's name.");
        assert!(
            tools.contains(&"mcp__denkocut__status".to_string()),
            "{tools:?}"
        );
        let (second, tools) =
            ask("Call the status tool once more, then reply with just the number of clips.");
        assert_eq!(first, second, "one process answered both");
        assert!(
            tools.contains(&"mcp__denkocut__status".to_string()),
            "{tools:?}"
        );
        close_sessions(&runs);
    }

    #[test]
    fn claude_code_lists_each_model_once_with_its_default_first() {
        let answer = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": "models", "response": { "models": [
            { "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)", "description": "Opus 5.5 · Best for everyday" },
            { "value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2", "description": "Toughest" },
            { "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5", "description": "Everyday" },
            { "value": "claude-opus-5-5", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5 (again)" },
            { "value": "bad", "resolvedModel": "--x" }
        ] } } });
        let models = claude_models(&answer);
        let named: Vec<(&str, &str, bool)> = models
            .iter()
            .map(|m| (m.id.as_str(), m.name.as_str(), m.default))
            .collect();
        assert_eq!(
            named,
            [
                ("claude-opus-5-5", "Opus 5.5", true),
                ("claude-fable-5-2", "Fable 5.2", false)
            ]
        );
        assert!(claude_models(&json!({})).is_empty());
    }

    #[test]
    fn codex_app_server_marks_its_default() {
        let answer = json!({ "id": 2, "result": { "data": [
            { "id": "gpt-6-luna", "displayName": "GPT-6-Luna", "isDefault": true },
            { "id": "gpt-5.6-terra", "displayName": "GPT-5.6-Terra", "isDefault": false },
            { "id": "secret", "displayName": "Hidden", "hidden": true }
        ] } });
        let models = codex_app_models(&answer);
        assert_eq!(models.len(), 2);
        assert!(models[0].default && !models[1].default);
        assert_eq!(models[1].name, "GPT-5.6-Terra");
    }

    /// The real CLIs, on this computer (ignored unless asked for; nothing is
    /// spent). `cargo test -p denkocut-desktop --lib real_model_lists -- --ignored`
    #[test]
    #[ignore]
    fn real_model_lists_name_a_default() {
        for runtime in [Runtime::Claude, Runtime::Codex] {
            let models = models_of(runtime).unwrap();
            eprintln!(
                "{}: {:?}",
                runtime.name(),
                models
                    .iter()
                    .map(|m| (&m.id, m.default))
                    .collect::<Vec<_>>()
            );
            assert!(!models.is_empty(), "{} listed nothing", runtime.name());
            assert!(
                models.iter().any(|m| m.default),
                "{} marked no default",
                runtime.name()
            );
        }
    }

    #[test]
    fn codex_lists_the_models_its_own_picker_shows_in_its_order() {
        let text = r#"warning: something on stderr
{"models":[
 {"slug":"hidden-one","display_name":"Hidden","visibility":"hide","priority":1},
 {"slug":"gpt-5.6-luna","display_name":"GPT-5.6-Luna","description":"Fast","visibility":"list","priority":4},
 {"slug":"gpt-6-luna","display_name":"GPT-6-Luna","description":"New","visibility":"list","priority":2},
 {"slug":"--bad","display_name":"Bad","visibility":"list","priority":3}
]}"#;
        let ids: Vec<String> = codex_models(text).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["gpt-6-luna", "gpt-5.6-luna"]);
        assert!(codex_models("not json").is_empty());
        assert!(codex_models("{\"models\":7}").is_empty());
    }

    #[test]
    fn a_failed_run_says_why() {
        let runs = CliRuns::default();
        let Some(fake) = run_fake(
            &runs,
            "fail",
            Runtime::Claude,
            "not json\n",
            &[("FAKE_CLI_EXIT", "1")],
        ) else {
            return;
        };
        let (seen, exit) = until_exit(&fake);
        assert!(seen.is_empty(), "non-JSON lines aren't forwarded");
        assert_eq!(exit["code"], 1);
        assert_eq!(exit["stderr"], "fake cli finished");
    }

    #[test]
    fn stop_kills_the_child() {
        let runs = CliRuns::default();
        let first = CLAUDE_EVENTS.lines().next().unwrap();
        let Some(fake) = run_fake(
            &runs,
            "stop",
            Runtime::Claude,
            first,
            &[("FAKE_CLI_HANG", "1")],
        ) else {
            return;
        };
        let event = fake.events.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(event["event"]["subtype"], "init");
        let started = Instant::now();
        runs.stop(fake.id);
        let (_, exit) = until_exit(&fake);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(exit["stopped"], true);
        assert_eq!(exit["stderr"], "");
        assert!(runs.runs.lock().unwrap().is_empty());
    }

    #[test]
    fn stop_all_kills_every_run() {
        let runs = CliRuns::default();
        let first = CODEX_EVENTS.lines().next().unwrap();
        let fakes: Vec<Fake> = ["all-1", "all-2"]
            .iter()
            .filter_map(|n| run_fake(&runs, n, Runtime::Codex, first, &[("FAKE_CLI_HANG", "1")]))
            .collect();
        for fake in &fakes {
            fake.events.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        runs.stop_all();
        for fake in &fakes {
            assert_eq!(until_exit(fake).1["stopped"], true);
        }
    }

    #[test]
    fn a_tool_that_isnt_denkocuts_stops_the_run_before_anything_else_is_shown() {
        let runs = CliRuns::default();
        let lines = concat!(
            r#"{"type":"system","subtype":"init","session_id":"3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11","tools":["Bash","mcp__denkocut__cut"],"mcp_servers":[{"name":"denkocut","status":"connected"}]}"#,
            "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"never shown"}]}}"#,
            "\n"
        );
        let Some(fake) = run_fake(
            &runs,
            "blocked",
            Runtime::Claude,
            lines,
            &[("FAKE_CLI_HANG", "1")],
        ) else {
            return;
        };
        let (seen, exit) = until_exit(&fake);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["type"], "blocked");
        assert!(seen[0]["message"].as_str().unwrap().contains("Bash"));
        assert_eq!(exit["blocked"], true);
        assert_eq!(exit["stopped"], false);
    }
}
