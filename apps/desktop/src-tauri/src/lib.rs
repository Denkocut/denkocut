//! Each AI service's key lives in the operating system's keychain, and AI
//! requests go out from here with the key attached (`ai_fetch`), so the web
//! view never sees a key.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use denkocut_engine::commands::{self, AutoApply, Ctx, Progress};
use denkocut_engine::model::Author;
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_http::reqwest;
use tauri_plugin_http::reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION};
use tauri_plugin_http::reqwest::Url;

mod agents_cli;
mod cloud;
mod kits;
mod support;

const KEYCHAIN_SERVICE: &str = "DenkoCut";

/// A background job's progress (the preview copies, `proxy`, or any call made
/// with `background`) goes out as `background-progress`, so it never
/// overwrites the running task's `engine-progress`.
#[tauri::command]
async fn engine(
    app: AppHandle,
    name: String,
    args: Value,
    author: String,
    auto_apply: Option<AutoApply>,
    background: Option<bool>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let event = if name == "proxy" || background == Some(true) {
            "background-progress"
        } else {
            "engine-progress"
        };
        let progress: Progress = Arc::new(move |line: &str| {
            let _ = app.emit(event, line.to_string());
        });
        let mut ctx = Ctx::new(Author::parse(&author), progress);
        ctx.auto_apply = auto_apply;
        commands::run_json(&name, args, &ctx).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A path as the asset protocol compares it: canonical when it exists, so
/// letter case and Windows' `\\?\` prefix match what the web view asks for.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The asset protocol's static scope is empty. `.denkocut` folders are named
/// because dot-file rules would hide them on macOS. The paths come from the
/// engine's own status of the project, never from the web view.
#[tauri::command]
async fn allow_project_files(app: AppHandle, project: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = Ctx::new(Author::human(), Arc::new(|_: &str| {}));
        let status = commands::run_json("status", json!({ "project": project }), &ctx)
            .map_err(|e| e.to_string())?;
        let folder = status["project"]
            .as_str()
            .ok_or("The engine's status names no project folder.")?;
        let folder = canonical(Path::new(folder));
        let scope = app.asset_protocol_scope();
        scope
            .allow_directory(&folder, true)
            .map_err(|e| e.to_string())?;
        for inner in ["proxies", "renders"] {
            scope
                .allow_directory(folder.join(".denkocut").join(inner), true)
                .map_err(|e| e.to_string())?;
        }
        for inner in ["luts", "scopes", "posters"] {
            scope
                .allow_directory(folder.join(".denkocut").join("cache").join(inner), false)
                .map_err(|e| e.to_string())?;
        }
        scope
            .allow_directory(
                folder.join(".denkocut").join("cache").join("graphics"),
                true,
            )
            .map_err(|e| e.to_string())?;
        for clip in status["clips"].as_array().into_iter().flatten() {
            if let Some(path) = clip["path"].as_str() {
                scope
                    .allow_file(canonical(Path::new(path)))
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The path comes from the engine's own brand kit on this computer, never
/// from the web view.
#[tauri::command]
async fn allow_brand_font(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = Ctx::new(Author::human(), Arc::new(|_: &str| {}));
        let kit = commands::run_json("brand-kit", json!({}), &ctx).map_err(|e| e.to_string())?;
        if let Some(font) = kit["font"]
            .as_str()
            .filter(|f| denkocut_engine::brand::is_font_file(f))
        {
            app.asset_protocol_scope()
                .allow_file(canonical(Path::new(font)))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The path comes from the engine's own brand kit on this computer, never
/// from the web view, and a logo is a .png or .svg (the engine checks), so
/// nothing else can be read.
#[tauri::command]
async fn brand_logo() -> Result<tauri::ipc::Response, String> {
    /// Larger files aren't logos; the web view scales what it gets down anyway.
    const MAX: u64 = 8 * 1024 * 1024;
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = Ctx::new(Author::human(), Arc::new(|_: &str| {}));
        let kit = commands::run_json("brand-kit", json!({}), &ctx).map_err(|e| e.to_string())?;
        let Some(logo) = kit["logo"].as_str() else {
            return Ok(tauri::ipc::Response::new(Vec::new()));
        };
        let size = std::fs::metadata(logo)
            .map_err(|_| {
                "Couldn't read the brand kit's logo. Choose it again in Brand kit.".to_string()
            })?
            .len();
        if size > MAX {
            return Err(
                "The brand kit's logo is larger than 8 MB. Choose a smaller file in Brand kit."
                    .to_string(),
            );
        }
        let bytes = std::fs::read(logo).map_err(|_| {
            "Couldn't read the brand kit's logo. Choose it again in Brand kit.".to_string()
        })?;
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `None` means the Anthropic key.
fn key_slot(provider: Option<&str>) -> Result<(&'static str, Option<&'static str>), String> {
    match provider.unwrap_or("anthropic") {
        "anthropic" => Ok(("anthropic-api-key", Some("ANTHROPIC_API_KEY"))),
        "openrouter" => Ok(("openrouter-api-key", Some("OPENROUTER_API_KEY"))),
        "local" => Ok(("local-api-key", None)),
        "custom" => Ok(("custom-api-key", None)),
        // Speech services, read by the engine itself (speech_cloud.rs).
        "deepgram" => Ok(("deepgram-api-key", Some("DEEPGRAM_API_KEY"))),
        "assemblyai" => Ok(("assemblyai-api-key", Some("ASSEMBLYAI_API_KEY"))),
        "elevenlabs" => Ok(("elevenlabs-api-key", Some("ELEVENLABS_API_KEY"))),
        other => Err(format!("DenkoCut doesn't know the AI service \"{other}\".")),
    }
}

fn keychain(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, account).map_err(|e| e.to_string())
}

/// `origin` is set only for the custom service: the address the key was
/// saved for, the only place it is sent.
struct SavedKey {
    key: String,
    origin: Option<String>,
}

/// A bare key with no origin goes nowhere until it's saved again.
fn parse_custom_entry(text: &str) -> SavedKey {
    let parsed: Option<Value> = serde_json::from_str(text).ok();
    let field = |name: &str| {
        parsed
            .as_ref()
            .and_then(|v| v[name].as_str())
            .map(str::to_string)
    };
    match (field("origin"), field("key")) {
        (Some(origin), Some(key)) => SavedKey {
            key,
            origin: Some(origin),
        },
        _ => SavedKey {
            key: text.to_string(),
            origin: None,
        },
    }
}

/// It stays on this side; the web view only learns whether there is one.
fn saved_key(provider: Option<&str>) -> Result<Option<SavedKey>, String> {
    // DenkoCut AI: the session token, for the AI gateway's address only.
    if provider == Some("denkocut") {
        return Ok(cloud::ai_session().map(|(origin, token)| SavedKey {
            key: token,
            origin: Some(origin),
        }));
    }
    let (account, env) = key_slot(provider)?;
    let stored = keychain(account)
        .ok()
        .and_then(|entry| entry.get_password().ok());
    let saved = match stored {
        Some(text) if provider == Some("custom") => parse_custom_entry(&text),
        Some(key) => SavedKey { key, origin: None },
        None => match env.and_then(|name| std::env::var(name).ok()) {
            Some(key) => SavedKey { key, origin: None },
            None => return Ok(None),
        },
    };
    let key = saved.key.trim().to_string();
    Ok((!key.is_empty()).then_some(SavedKey {
        key,
        origin: saved.origin,
    }))
}

/// For DenkoCut AI: whether someone is signed in.
#[tauri::command]
fn has_api_key(provider: Option<String>) -> Result<bool, String> {
    Ok(saved_key(provider.as_deref())?.is_some())
}

fn origin_of(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// The custom service's key is saved with the origin of its address
/// (`base_url`), and is only ever sent there.
#[tauri::command]
fn set_api_key(
    provider: Option<String>,
    key: String,
    base_url: Option<String>,
) -> Result<(), String> {
    let (account, _) = key_slot(provider.as_deref())?;
    let key = key.trim();
    if key.is_empty() {
        return Err("The key is empty.".into());
    }
    let entry = if provider.as_deref() == Some("custom") {
        let base = base_url
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .ok_or("Enter the service's address before saving its key.")?;
        let url = Url::parse(base)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .ok_or_else(|| format!("{base} isn't a web address."))?;
        json!({ "origin": origin_of(&url), "key": key }).to_string()
    } else {
        key.to_string()
    };
    keychain(account)?
        .set_password(&entry)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_api_key(provider: Option<String>) -> Result<(), String> {
    let (account, _) = key_slot(provider.as_deref())?;
    match keychain(account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

const ANTHROPIC_ORIGIN: &str = "https://api.anthropic.com";
const OPENROUTER_ORIGIN: &str = "https://openrouter.ai";

/// Headers the web view may not set: credentials (the key is added here) and
/// connection-level headers the HTTP client manages itself.
const DROPPED_HEADERS: [&str; 9] = [
    "authorization",
    "x-api-key",
    "proxy-authorization",
    "cookie",
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "accept-encoding",
];

/// Check that a request for `provider` goes where that service lives:
/// Anthropic's and OpenRouter's own origins, this computer for local
/// servers, and for the custom service the origin its key was saved for
/// (any origin when it has no key). Only API paths (`/v1/...`) are allowed.
fn check_destination(provider: &str, url: &Url, saved: Option<&SavedKey>) -> Result<(), String> {
    let origin = origin_of(url);
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || !url.path().contains("/v1/")
    {
        return Err(format!(
            "DenkoCut only sends AI requests to API addresses (…/v1/…), not {origin}{}.",
            url.path()
        ));
    }
    match provider {
        "anthropic" if origin == ANTHROPIC_ORIGIN => Ok(()),
        "anthropic" => Err(format!("Claude requests only go to {ANTHROPIC_ORIGIN}.")),
        "openrouter" if origin == OPENROUTER_ORIGIN => Ok(()),
        "openrouter" => Err(format!(
            "OpenRouter requests only go to {OPENROUTER_ORIGIN}."
        )),
        "local" if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) => Ok(()),
        "local" => Err(format!(
            "Only model servers on this computer can be used here, not {origin}."
        )),
        "denkocut" => match saved.and_then(|s| s.origin.as_deref()) {
            Some(ai) if ai == origin && url.path().starts_with("/v1/messages") => Ok(()),
            Some(_) => Err("DenkoCut AI requests only go to DenkoCut cloud.".into()),
            None => Err("Sign in to DenkoCut to use DenkoCut AI.".into()),
        },
        "custom" => match saved.map(|s| s.origin.as_deref()) {
            None => Ok(()),
            Some(Some(saved_for)) if saved_for == origin => Ok(()),
            Some(Some(saved_for)) => Err(format!(
                "The key for this service was saved for {saved_for}, so it isn't sent to {origin}. Save the key again to use it there."
            )),
            Some(None) => Err(
                "Save this service's key again, so DenkoCut knows which address it belongs to."
                    .into(),
            ),
        },
        other => Err(format!(
            "DenkoCut doesn't know the AI service \"{other}\"."
        )),
    }
}

fn on_origin(url: &Url, origin: &str) -> Result<Url, String> {
    let mut moved = Url::parse(origin).map_err(|e| e.to_string())?;
    moved.set_path(url.path());
    moved.set_query(url.query());
    Ok(moved)
}

fn request_headers(
    provider: &str,
    sent: &[(String, String)],
    key: Option<&str>,
) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    for (name, value) in sent {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| format!("\"{name}\" isn't a valid header name."))?;
        if DROPPED_HEADERS.contains(&name.as_str()) {
            continue;
        }
        let value = HeaderValue::from_str(value)
            .map_err(|_| format!("The {name} header has characters a request can't carry."))?;
        headers.append(name, value);
    }
    let Some(key) = key else {
        return Ok(headers);
    };
    let secret = |value: String| {
        let mut value = HeaderValue::from_str(&value).map_err(|_| {
            "The saved key has characters a request can't carry. Save it again.".to_string()
        })?;
        value.set_sensitive(true);
        Ok::<_, String>(value)
    };
    let (api_key, bearer) = match provider {
        "anthropic" | "local" => (true, false),
        "openrouter" | "denkocut" => (false, true),
        // Compatible services differ in which header they read.
        _ => (true, true),
    };
    if api_key {
        headers.insert("x-api-key", secret(key.to_string())?);
    }
    if bearer {
        headers.insert(AUTHORIZATION, secret(format!("Bearer {key}"))?);
    }
    Ok(headers)
}

/// Never follows redirects, so a reply can't send the key on to another
/// address.
fn ai_client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

#[derive(serde::Deserialize)]
struct AiRequest {
    provider: String,
    url: String,
    method: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
}

#[derive(Default)]
struct AiRequests {
    next: AtomicU32,
    running: Arc<Mutex<HashMap<u32, tauri::async_runtime::JoinHandle<()>>>>,
}

fn send_event(events: &Channel, event: Value) -> Result<(), String> {
    events
        .send(InvokeResponseBody::Json(event.to_string()))
        .map_err(|e| e.to_string())
}

/// Events: `head` (status and headers), the body as raw chunks, then `end`,
/// or `error`.
async fn stream_reply(request: reqwest::RequestBuilder, events: &Channel) {
    let streamed: Result<(), String> = async {
        let mut response = request.send().await.map_err(|e| e.to_string())?;
        let headers: Vec<(&str, &str)> = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
            .collect();
        let head =
            json!({ "type": "head", "status": response.status().as_u16(), "headers": headers });
        send_event(events, head)?;
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            events
                .send(InvokeResponseBody::Raw(chunk.to_vec()))
                .map_err(|e| e.to_string())?;
        }
        send_event(events, json!({ "type": "end" }))
    }
    .await;
    if let Err(message) = streamed {
        let _ = send_event(events, json!({ "type": "error", "message": message }));
    }
}

/// A request that would go somewhere its service doesn't live is refused
/// before anything is sent.
#[tauri::command]
async fn ai_fetch(
    requests: tauri::State<'_, AiRequests>,
    request: AiRequest,
    on_event: Channel,
) -> Result<u32, String> {
    let mut url =
        Url::parse(&request.url).map_err(|_| format!("{} isn't a web address.", request.url))?;
    let provider = request.provider.as_str();
    let saved = saved_key(Some(provider))?;
    // DenkoCut AI's address is known only here: the web view's request keeps its path.
    if let Some(gateway) = saved
        .as_ref()
        .and_then(|s| s.origin.as_deref())
        .filter(|_| provider == "denkocut")
    {
        url = on_origin(&url, gateway)?;
    }
    check_destination(provider, &url, saved.as_ref())?;
    let method = match request.method.to_ascii_uppercase().as_str() {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        other => return Err(format!("AI requests can't use {other}.")),
    };
    let key = saved.as_ref().map(|s| s.key.as_str());
    let headers = request_headers(provider, &request.headers, key)?;
    let mut outgoing = ai_client()?.request(method, url).headers(headers);
    if let Some(body) = request.body {
        outgoing = outgoing.body(body);
    }
    let id = requests.next.fetch_add(1, Ordering::Relaxed);
    let running = Arc::clone(&requests.running);
    let mut tracked = requests
        .running
        .lock()
        .map_err(|_| "The list of AI requests is damaged. Restart DenkoCut.".to_string())?;
    // The task removes itself when it's done; holding the lock here makes
    // sure that happens after it was added.
    let task = tauri::async_runtime::spawn(async move {
        stream_reply(outgoing, &on_event).await;
        if let Ok(mut running) = running.lock() {
            running.remove(&id);
        }
    });
    tracked.insert(id, task);
    Ok(id)
}

/// Dropping the task closes the connection and ends the web view's channel.
#[tauri::command]
fn ai_fetch_cancel(requests: tauri::State<'_, AiRequests>, id: u32) {
    if let Ok(mut running) = requests.running.lock() {
        if let Some(task) = running.remove(&id) {
            task.abort();
        }
    }
}

/// What's downloaded stays, and the next download carries on.
#[tauri::command]
fn speech_download_stop() {
    denkocut_engine::speech_models::stop();
}

/// Only when the person allowed stills for this video, and only JPEGs
/// in this project's own shots or graphics cache: nothing else can be read
/// this way.
#[tauri::command]
fn read_still(project: String, path: String) -> Result<String, String> {
    use base64::Engine as _;
    let allowed = denkocut_engine::project::Project::open(Path::new(&project))
        .map(|p| p.file.agents_see_stills)
        .map_err(|e| e.to_string())?;
    if !allowed {
        return Err("Stills from this video aren't allowed to leave this computer.".into());
    }
    let cache = Path::new(&project).join(".denkocut").join("cache");
    let file = Path::new(&path).canonicalize().map_err(|e| e.to_string())?;
    if !is_agent_picture(&cache, &file) {
        return Err("Only stills from this project's shots and graphics can be read.".into());
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// `file` is canonical, so a link can't lead outside.
fn is_agent_picture(cache: &Path, file: &Path) -> bool {
    let within = |dir: &str| {
        cache
            .join(dir)
            .canonicalize()
            .is_ok_and(|dir| file.parent() == Some(dir.as_path()))
    };
    match file.extension().and_then(|e| e.to_str()) {
        Some("jpg") => within("shots") || within("graphics"),
        Some("png") => within("graphics"),
        _ => false,
    }
}

#[tauri::command]
fn engine_tools(area: Option<denkocut_engine::agents::Area>) -> Value {
    let area = area.unwrap_or_default();
    let tools: Vec<Value> = commands::list()
        .into_iter()
        .filter(|c| denkocut_engine::agents::offers(area, c.name))
        .map(|c| json!({ "name": c.name, "description": c.description, "input_schema": c.input_schema }))
        .collect();
    json!({ "instructions": denkocut_engine::guide::for_tools(), "tools": tools, "tastes": area.tastes() })
}

/// Placed after the guide, which they win over. Read fresh each time: they
/// change.
#[tauri::command]
fn agent_preferences() -> Option<String> {
    denkocut_engine::preferences::for_agents()
}

/// So the UI notices changes made elsewhere, such as Claude Code working over
/// MCP or the CLI.
#[tauri::command]
fn project_stamp(project: String) -> String {
    let dir = std::path::Path::new(&project).join(".denkocut");
    let mut paths = vec![dir.join("project.json"), dir.join("history.jsonl")];
    if let Ok(entries) = std::fs::read_dir(dir.join("index")) {
        let mut index: Vec<_> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        index.sort();
        paths.extend(index);
    }
    paths
        .iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(path).ok()?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            Some(format!("{}:{}:{}", path.display(), meta.len(), modified))
        })
        .collect::<Vec<_>>()
        .join("|")
}

#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    let target = std::path::Path::new(&path);
    if !target.exists() {
        return Err(format!("{path} is no longer there."));
    }
    #[cfg(target_os = "windows")]
    let started = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let started = std::process::Command::new("open")
        .arg("-R")
        .arg(target)
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let started = std::process::Command::new("xdg-open")
        .arg(target.parent().unwrap_or(target))
        .spawn();
    started.map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn startup_folder() -> Option<String> {
    std::env::args()
        .nth(1)
        .filter(|a| !a.starts_with('-'))
        .or_else(|| std::env::var("DENKOCUT_OPEN").ok())
        .filter(|p| std::path::Path::new(p).is_dir())
}

/// A Mac app opened from the Dock or Finder starts with a short PATH
/// (`/usr/bin:/bin:/usr/sbin:/sbin`), so FFmpeg, whisper-cli, Node, Claude
/// Code and Codex installed with Homebrew, npm, nvm or their own installers
/// aren't found, and an npm-installed `claude` can't start Node.
#[cfg(target_os = "macos")]
fn use_login_path() {
    use std::process::{Command, Stdio};
    use std::time::Instant;
    const MARK: &str = "__DENKOCUT_PATH__";
    let mut dirs: Vec<PathBuf> = Vec::new();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let script = format!("printf '{MARK}%s{MARK}' \"$PATH\"");
    if let Ok(mut child) = Command::new(&shell)
        .args(["-l", "-i", "-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(None) if started.elapsed() < Duration::from_secs(3) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(Some(_)) => break,
                _ => {
                    let _ = child.kill();
                    break;
                }
            }
        }
        if let Ok(out) = child.wait_with_output() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(path) = text.split(MARK).nth(1) {
                dirs.extend(std::env::split_paths(path));
            }
        }
    }
    dirs.extend(["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local").join("bin"));
    }
    if let Some(current) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&current));
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    dirs.retain(|d| {
        let new = !seen.contains(d);
        seen.push(d.clone());
        new
    });
    if let Ok(joined) = std::env::join_paths(dirs) {
        // Only this thread exists yet, so nothing reads the environment meanwhile.
        std::env::set_var("PATH", joined);
    }
}

pub fn run() {
    #[cfg(target_os = "macos")]
    use_login_path();
    let started = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AiRequests::default())
        .manage(agents_cli::CliRuns::default())
        // A Chat here run streams into the page: once it reloads or its
        // window closes, the run is stopped.
        .on_page_load(|webview, payload| {
            if support::is_editor(webview.label())
                && payload.event() == tauri::webview::PageLoadEvent::Started
            {
                webview.state::<agents_cli::CliRuns>().stop_all();
            }
        })
        .on_window_event(|window, event| {
            if support::is_editor(window.label()) && matches!(event, tauri::WindowEvent::Destroyed)
            {
                window.state::<agents_cli::CliRuns>().stop_all();
            }
        })
        .invoke_handler(tauri::generate_handler![
            engine,
            engine_tools,
            agent_preferences,
            read_still,
            allow_project_files,
            allow_brand_font,
            brand_logo,
            has_api_key,
            set_api_key,
            clear_api_key,
            ai_fetch,
            ai_fetch_cancel,
            speech_download_stop,
            cloud::cloud_available,
            cloud::cloud_fetch,
            cloud::cloud_open_billing,
            cloud::cloud_upload_review,
            cloud::cloud_email_start,
            cloud::cloud_email_verify,
            cloud::cloud_sign_in_browser,
            cloud::cloud_sign_in_cancel,
            cloud::cloud_sign_out,
            kits::brand_kit_files,
            kits::save_shared_kit_file,
            project_stamp,
            reveal_path,
            startup_folder,
            support::open_support_chat,
            support::open_support_email,
            agents_cli::cli_agent_detect,
            agents_cli::cli_agent_models,
            agents_cli::cli_agent_run,
            agents_cli::cli_agent_steer,
            agents_cli::cli_agent_stop
        ])
        .run(tauri::generate_context!());
    if let Err(err) = started {
        eprintln!("DenkoCut could not start: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn the_agent_reads_only_pictures_the_engine_made_for_it() {
        let root = std::env::temp_dir().join(format!("denkocut-pictures-{}", std::process::id()));
        let cache = root.join(".denkocut").join("cache");
        for dir in ["shots", "graphics", "graphics/deeper", "proxies"] {
            std::fs::create_dir_all(cache.join(dir)).unwrap();
        }
        let file = |rel: &str| {
            let path = cache.join(rel);
            std::fs::write(&path, b"x").unwrap();
            path.canonicalize().unwrap()
        };
        assert!(is_agent_picture(&cache, &file("shots/a.jpg")));
        assert!(is_agent_picture(&cache, &file("graphics/a-over.jpg")));
        assert!(is_agent_picture(&cache, &file("graphics/a-strip.png")));
        assert!(!is_agent_picture(&cache, &file("shots/a.png")));
        assert!(!is_agent_picture(&cache, &file("graphics/deeper/a.png")));
        assert!(!is_agent_picture(&cache, &file("proxies/a.jpg")));
        assert!(!is_agent_picture(&cache, &file("graphics/a.json")));
        let outside = root.join("a.png");
        std::fs::write(&outside, b"x").unwrap();
        assert!(!is_agent_picture(&cache, &outside.canonicalize().unwrap()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn custom_key(origin: Option<&str>) -> SavedKey {
        SavedKey {
            key: "secret".into(),
            origin: origin.map(str::to_string),
        }
    }

    #[test]
    fn anthropic_and_openrouter_only_go_to_their_own_origin() {
        let ok = |p: &str, u: &str| check_destination(p, &url(u), None).is_ok();
        assert!(ok("anthropic", "https://api.anthropic.com/v1/messages"));
        assert!(ok(
            "anthropic",
            "https://api.anthropic.com:443/v1/models?limit=1000"
        ));
        assert!(!ok("anthropic", "http://api.anthropic.com/v1/messages"));
        assert!(!ok(
            "anthropic",
            "https://api.anthropic.com.evil.test/v1/messages"
        ));
        assert!(!ok("anthropic", "https://openrouter.ai/api/v1/messages"));
        assert!(!ok("anthropic", "https://api.anthropic.com/oauth/token"));
        assert!(!ok(
            "anthropic",
            "https://user:pw@api.anthropic.com/v1/messages"
        ));
        assert!(ok("openrouter", "https://openrouter.ai/api/v1/messages"));
        assert!(!ok("openrouter", "https://api.anthropic.com/v1/messages"));
        assert!(!ok("unknown", "https://api.anthropic.com/v1/messages"));
    }

    #[test]
    fn local_servers_are_loopback_only() {
        let ok = |u: &str| check_destination("local", &url(u), None).is_ok();
        assert!(ok("http://localhost:11434/v1/messages"));
        assert!(ok("http://127.0.0.1:1234/v1/models"));
        assert!(ok("https://[::1]:8080/v1/messages"));
        assert!(!ok("http://192.168.1.20:11434/v1/messages"));
        assert!(!ok("http://localhost.evil.test/v1/messages"));
        assert!(!ok("http://localhost:11434/api/tags"));
        let saved = custom_key(None);
        assert!(check_destination(
            "local",
            &url("http://example.com/v1/messages"),
            Some(&saved)
        )
        .is_err());
    }

    #[test]
    fn denkocut_ai_only_goes_to_the_gateway_and_needs_a_sign_in() {
        let session = custom_key(Some("https://ai.denkocut.test"));
        let check = |u: &str, saved: Option<&SavedKey>| {
            check_destination("denkocut", &url(u), saved).is_ok()
        };
        assert!(check(
            "https://ai.denkocut.test/v1/messages?beta=true",
            Some(&session)
        ));
        assert!(!check("https://ai.denkocut.test/v1/ai", Some(&session)));
        assert!(!check(
            "https://api.anthropic.com/v1/messages",
            Some(&session)
        ));
        assert!(!check("https://ai.denkocut.test/v1/messages", None));
        let moved = on_origin(
            &url("https://denkocut.invalid/v1/messages?beta=true"),
            "https://ai.denkocut.test",
        )
        .unwrap();
        assert_eq!(
            moved.as_str(),
            "https://ai.denkocut.test/v1/messages?beta=true"
        );
        let headers = request_headers("denkocut", &[], Some("tok")).unwrap();
        assert_eq!(headers.get(AUTHORIZATION).unwrap(), "Bearer tok");
        assert!(headers.get("x-api-key").is_none());
    }

    #[test]
    fn a_custom_key_only_goes_to_the_origin_it_was_saved_for() {
        let target = url("https://gateway.example.com/anthropic/v1/messages");
        let check = |saved: Option<&SavedKey>| check_destination("custom", &target, saved);
        assert!(check(None).is_ok());
        assert!(check(Some(&custom_key(Some("https://gateway.example.com")))).is_ok());
        assert!(check(Some(&custom_key(Some("https://other.example.com")))).is_err());
        assert!(check(Some(&custom_key(Some("http://gateway.example.com")))).is_err());
        // A key saved before origins were recorded goes nowhere.
        assert!(check(Some(&custom_key(None))).is_err());
    }

    #[test]
    fn custom_entries_carry_their_origin() {
        let entry = parse_custom_entry(r#"{"origin":"https://a.example","key":"k1"}"#);
        assert_eq!(entry.key, "k1");
        assert_eq!(entry.origin.as_deref(), Some("https://a.example"));
        let legacy = parse_custom_entry("sk-plain");
        assert_eq!(legacy.key, "sk-plain");
        assert_eq!(legacy.origin, None);
    }

    fn sent() -> Vec<(String, String)> {
        [
            ("x-api-key", "keychain"),
            ("Authorization", "Bearer keychain"),
            ("Cookie", "a=b"),
            ("content-type", "application/json"),
            ("anthropic-version", "2023-06-01"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    fn header(headers: &HeaderMap, name: &str) -> Option<String> {
        headers.get(name).map(|v| v.to_str().unwrap().to_string())
    }

    #[test]
    fn the_web_views_credentials_are_replaced_by_the_saved_key() {
        let anthropic = request_headers("anthropic", &sent(), Some("sk-ant")).unwrap();
        assert_eq!(header(&anthropic, "x-api-key").as_deref(), Some("sk-ant"));
        assert_eq!(header(&anthropic, "authorization"), None);
        assert_eq!(header(&anthropic, "cookie"), None);
        assert_eq!(
            header(&anthropic, "content-type").as_deref(),
            Some("application/json")
        );
        assert_eq!(
            header(&anthropic, "anthropic-version").as_deref(),
            Some("2023-06-01")
        );
        assert!(anthropic.get("x-api-key").unwrap().is_sensitive());

        let openrouter = request_headers("openrouter", &sent(), Some("sk-or")).unwrap();
        assert_eq!(
            header(&openrouter, "authorization").as_deref(),
            Some("Bearer sk-or")
        );
        assert_eq!(header(&openrouter, "x-api-key"), None);

        let custom = request_headers("custom", &sent(), Some("k")).unwrap();
        assert_eq!(header(&custom, "x-api-key").as_deref(), Some("k"));
        assert_eq!(
            header(&custom, "authorization").as_deref(),
            Some("Bearer k")
        );

        let local = request_headers("local", &sent(), Some("lk")).unwrap();
        assert_eq!(header(&local, "x-api-key").as_deref(), Some("lk"));
        assert_eq!(header(&local, "authorization"), None);

        let keyless = request_headers("local", &sent(), None).unwrap();
        assert_eq!(header(&keyless, "x-api-key"), None);
        assert_eq!(header(&keyless, "authorization"), None);
    }
}
