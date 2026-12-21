//! stdout carries protocol messages only; progress and logs go to stderr.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use denkocut_engine::agents;
use denkocut_engine::commands::{self, AutoApply, Ctx};
use denkocut_engine::error::Code;
use denkocut_engine::model::{Author, AuthorKind};
use denkocut_engine::ENGINE_VERSION;
use serde_json::{json, Value};

const DEFAULT_PROTOCOL: &str = "2025-06-18";

const SEEN_EVERY: Duration = Duration::from_secs(60);

fn reply(
    out: &mut impl Write,
    id: Value,
    result: Result<Value, (i64, String)>,
) -> std::io::Result<()> {
    let message = match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message, "data": { "code": rpc_code(code) } },
        }),
    };
    writeln!(out, "{message}")?;
    out.flush()
}

/// An unknown method isn't the caller's bad input, it's something that
/// doesn't exist.
fn rpc_code(code: i64) -> Code {
    match code {
        -32601 => Code::NotFound,
        -32700 | -32600 | -32602 => Code::InvalidInput,
        _ => Code::Failed,
    }
}

/// Read when a client connects, so a new session sees the latest preferences.
fn instructions() -> String {
    match denkocut_engine::preferences::for_agents() {
        Some(block) => format!(
            "{}

{block}",
            denkocut_engine::guide::for_tools()
        ),
        None => denkocut_engine::guide::for_tools(),
    }
}

/// `area` leaves out of the tool list the commands an agent for that area
/// can't use (`agents::offers`); calling one still reaches the engine.
pub fn serve(
    fixed: Option<Author>,
    auto_apply: Option<AutoApply>,
    area: agents::Area,
) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut author = fixed.clone().unwrap_or_else(|| Author::agent("mcp-client"));
    let mut client: Option<String> = None;
    let mut seen: HashMap<PathBuf, Instant> = HashMap::new();

    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                reply(
                    &mut stdout,
                    Value::Null,
                    Err((-32700, format!("parse error: {e}"))),
                )?;
                continue;
            }
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        // Notifications (no id) need no reply.
        let Some(id) = message.get("id").cloned() else {
            continue;
        };

        let result = match method.as_str() {
            "initialize" => {
                if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str) {
                    client = Some(name.to_string());
                    if fixed.is_none() {
                        author = Author::agent(name);
                    }
                }
                let version = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_PROTOCOL);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "denkocut", "version": ENGINE_VERSION },
                    "instructions": instructions(),
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => {
                let tools: Vec<Value> = commands::list()
                    .into_iter()
                    .filter(|c| agents::offers(area, c.name))
                    .map(|c| json!({ "name": c.name, "description": c.description, "inputSchema": c.input_schema }))
                    .collect();
                Ok(json!({ "tools": tools }))
            }
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let mut ctx = Ctx::new(author.clone(), Arc::new(|m: &str| eprintln!("{m}")));
                ctx.auto_apply = auto_apply;
                note_seen(&mut seen, &args, &author, client.as_deref());
                // One command going wrong must not take the server down.
                match crate::guarded(|| commands::run_json(&name, args, &ctx)) {
                    Ok(value) => {
                        let text = match value.get("text").and_then(Value::as_str) {
                            Some(t) => t.to_string(),
                            None => serde_json::to_string_pretty(&value)?,
                        };
                        let mut content = vec![json!({ "type": "text", "text": text })];
                        if name == "shots" || name == "graphic-preview" {
                            content.extend(stills(&value));
                        }
                        Ok(json!({ "content": content, "isError": false }))
                    }
                    // The code is in the text too: many clients show the
                    // model only the text.
                    Err(e) => Ok(json!({
                        "content": [{ "type": "text", "text": format!("Error: {e}
                    code: {}", e.code()) }],
                        "structuredContent": { "ok": false, "error": e.to_string(), "code": e.code() },
                        "isError": true,
                    })),
                }
            }
            other => Err((-32601, format!("method not found: {other}"))),
        };
        reply(&mut stdout, id, result)?;
    }
    Ok(())
}

/// A dry run leaves no trace, and failing to record never fails the call.
fn note_seen(
    seen: &mut HashMap<PathBuf, Instant>,
    args: &Value,
    author: &Author,
    client: Option<&str>,
) {
    let Some(project) = args.get("project").and_then(Value::as_str) else {
        return;
    };
    if author.kind != AuthorKind::Agent || args.get("dry_run") == Some(&Value::Bool(true)) {
        return;
    }
    let project = PathBuf::from(project);
    if seen.get(&project).is_some_and(|t| t.elapsed() < SEEN_EVERY) {
        return;
    }
    // An agent that isn't listed is looked up again a minute later, in case
    // the person adds it meanwhile.
    if agents::record_seen(&project, author, client).is_ok() {
        seen.insert(project, Instant::now());
    }
}

/// A strip or sheet marked `"footage": false` shows nothing of the video, so
/// it needs no permission. A picture that can't be read is still named in the
/// text by its path.
fn stills(value: &Value) -> Vec<Value> {
    use base64::Engine as _;
    let allowed = value["stills_allowed"] == true;
    let stills = value["stills"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let pictures = value
        .get("sheet")
        .into_iter()
        .chain(value.get("strip"))
        .filter(|s| s.is_object());
    stills
        .iter()
        .filter(|_| allowed)
        .chain(pictures.filter(|s| allowed || s["footage"] == false))
        .filter_map(|s| {
            let path = s["path"].as_str()?;
            let mime = if path.ends_with(".png") {
                "image/png"
            } else {
                "image/jpeg"
            };
            Some((std::fs::read(path).ok()?, mime))
        })
        .map(|(bytes, mime)| {
            json!({
                "type": "image",
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                "mimeType": mime,
            })
        })
        .collect()
}
