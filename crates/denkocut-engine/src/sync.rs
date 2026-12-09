// SPDX-License-Identifier: AGPL-3.0-only
//! Agent chats and agent setups stay on each computer.
//!
//! Each version's lines are in the same order on every computer: a computer
//! sends a version's new lines saying how many it had before them, and the
//! cloud takes them only there. When another computer got there first, or is
//! editing that version, the lines that couldn't go move into a new version
//! ("Main, your changes") instead of being merged by guesswork.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::error::{conflict, failed, locked, not_found, Error, Result};
use crate::model::{Author, Event, MediaItem};
use crate::project::{Project, ProjectFile};
use crate::speech_cloud::{agent, api_session, Session};
use crate::util::{now, random_id, write_atomic, write_json};
use crate::versions;

/// The most lines one push carries (the cloud takes 100).
const PUSH_BATCH: usize = 100;
/// A hold lapses 5 minutes after it's taken or renewed; it's renewed once
/// less than half of that is left.
const RENEW_WHEN_LEFT: u64 = 150;

/// Kept in `.denkocut/sync/state.json`, never sent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    /// The project's name in the cloud: its folder's name when sync was turned on.
    pub key: String,
    /// Tells this project apart from another with the same folder name.
    pub sync_id: String,
    /// This copy of the project, as the cloud tells copies apart (two folders
    /// on one computer are two copies).
    pub replica: String,
    /// How many lines of each version's history the cloud has and this copy has too.
    #[serde(default)]
    pub counts: BTreeMap<String, usize>,
    /// The project file as last synced, and its revision in the cloud.
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub doc: Value,
    /// Small files as last synced: name in `.denkocut/` to sha256.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub holds: Vec<Hold>,
    #[serde(default)]
    pub last: Option<String>,
}

/// Someone editing a version: one copy of the project at a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hold {
    pub version: String,
    pub computer: String,
    pub user: HoldUser,
    /// Seconds since 1970 when it lapses unless renewed.
    pub until: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldUser {
    pub id: String,
    pub name: String,
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join("sync").join("state.json")
}

pub fn read_state(dir: &Path) -> Result<Option<State>> {
    match fs::read(state_path(dir)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write_state(dir: &Path, state: &State) -> Result<()> {
    fs::create_dir_all(dir.join("sync"))?;
    write_json(&state_path(dir), state)
}

pub fn start(p: &Project) -> Result<State> {
    if let Some(state) = read_state(&p.dir)? {
        return Ok(state);
    }
    let key = p
        .root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| p.file.name.clone());
    let state = State {
        key,
        sync_id: random_id(16),
        replica: random_id(12),
        ..State::default()
    };
    write_state(&p.dir, &state)?;
    Ok(state)
}

fn seconds_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// As of the last sync.
pub fn held_elsewhere(dir: &Path, version: &str) -> Result<Option<Hold>> {
    let Some(state) = read_state(dir)? else {
        return Ok(None);
    };
    let now = seconds_now();
    Ok(state
        .holds
        .into_iter()
        .find(|h| h.version == version && h.computer != state.replica && h.until > now))
}

pub fn held_error(hold: &Hold, version_name: &str) -> Error {
    locked(format!(
        "{} is editing {version_name} on another computer. Make your own version to change it (`version --action new`), or wait until they're done.",
        hold.user.name
    ))
}

struct Cloud {
    session: Session,
}

impl Cloud {
    fn new() -> Result<Self> {
        let session = api_session().ok_or_else(|| Error::ToolMissing {
            tool: "a DenkoCut sign-in".into(),
            hint: "Sign in to DenkoCut in the app's account menu (Creator and up), or set DENKOCUT_CLOUD_URL and DENKOCUT_CLOUD_TOKEN.".into(),
        })?;
        Ok(Self { session })
    }

    /// Answers `conflict` (409) as a result for the caller to read; every
    /// other failure is an error with the cloud's message.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        let url = format!("{}{path}", self.session.url);
        let auth = format!("Bearer {}", self.session.token);
        let a = agent();
        let sent = match (method, body) {
            ("GET", _) => a.get(&url).header("Authorization", &auth).call(),
            ("DELETE", _) => a.delete(&url).header("Authorization", &auth).call(),
            ("POST", Some(b)) => a.post(&url).header("Authorization", &auth).send_json(b),
            ("PUT", Some(b)) => a.put(&url).header("Authorization", &auth).send_json(b),
            _ => return Err(failed(format!("can't {method} {path}"))),
        };
        let mut response = sent.map_err(|e| failed(format!("couldn't reach DenkoCut: {e}")))?;
        let status = response.status().as_u16();
        let body: Value = response
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_json()
            .unwrap_or(Value::Null);
        let message = body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| format!("DenkoCut answered {status}"));
        match status {
            200..=299 | 409 => Ok((status, body)),
            401 => Err(Error::ToolMissing {
                tool: "a DenkoCut sign-in".into(),
                hint: format!("{message} The sign-in may have ended: sign in again in the app."),
            }),
            404 => Err(not_found(message)),
            _ => Err(failed(message)),
        }
    }
}

/// A path segment, percent-encoded (a project's key is its folder's name).
fn segment(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn read_lines(dir: &Path) -> Result<Vec<String>> {
    match fs::read_to_string(dir.join("history.jsonl")) {
        Ok(text) => Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(String::from)
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn own_lines(lines: &[String]) -> Result<BTreeMap<String, Vec<usize>>> {
    let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (n, text) in lines.iter().enumerate() {
        let line = versions::parse_line(text)
            .map_err(|e| failed(format!("history.jsonl line {} is not valid: {e}", n + 1)))?;
        out.entry(line.version).or_default().push(n);
    }
    Ok(out)
}

/// The cloud keeps each version's lines apart. A version copied before the
/// project was shared has its fork line among another version's lines, and
/// its own lines count only after that fork, so that version goes first.
fn in_history_order(mut pulled: Vec<(String, Vec<String>)>) -> Vec<(String, Vec<String>)> {
    let forked_in = |version: &str, lines: &[String]| {
        lines.iter().any(|l| {
            versions::parse_line(l)
                .is_ok_and(|line| matches!(&line.event, Event::Fork { id, .. } if id == version))
        })
    };
    let mut out = Vec::with_capacity(pulled.len());
    while !pulled.is_empty() {
        let next = pulled
            .iter()
            .position(|(version, _)| {
                !pulled
                    .iter()
                    .any(|(other, lines)| other != version && forked_in(version, lines))
            })
            .unwrap_or(0);
        out.push(pulled.remove(next));
    }
    out
}

fn retag(text: &str, version: &str) -> Result<String> {
    let mut value: Map<String, Value> = serde_json::from_str(text)?;
    value.insert("version".into(), Value::String(version.to_string()));
    Ok(serde_json::to_string(&value)?)
}

/// Moves `unsent` (indexes of `from`'s own lines, oldest first) into a new
/// version `id`: a copy of `from` as it stood before them, then those lines.
/// Another version copied from `from` after them now copies the new one, so
/// it keeps what it had.
fn move_to_new_version(
    lines: &mut Vec<String>,
    from: &str,
    unsent: &[usize],
    id: &str,
    name: &str,
    time: String,
) -> Result<()> {
    let Some(&first) = unsent.first() else {
        return Ok(());
    };
    let parsed: Vec<versions::Line> = lines
        .iter()
        .map(|l| versions::parse_line(l))
        .collect::<serde_json::Result<_>>()?;
    let chain = versions::line_indexes(&parsed, from)?;
    let at = chain
        .iter()
        .position(|&n| n == first)
        .ok_or_else(|| failed("the changes to move aren't in their version's history"))?;
    for (n, line) in parsed.iter().enumerate() {
        if let Event::Fork {
            id: other,
            from: parent,
            lines: Some(copies),
            ..
        } = &line.event
        {
            if parent == from && *copies > at && other != id {
                let mut value: Map<String, Value> = serde_json::from_str(&lines[n])?;
                value.insert("from".into(), Value::String(id.to_string()));
                value.insert("lines".into(), json!(copies + 1));
                lines[n] = serde_json::to_string(&value)?;
            }
        }
    }
    for &n in unsent {
        lines[n] = retag(&lines[n], id)?;
    }
    let fork = Event::Fork {
        id: id.to_string(),
        time,
        author: Author::human(),
        name: name.to_string(),
        from: from.to_string(),
        lines: Some(at),
    };
    lines.insert(first, versions::line_text(&fork, id)?);
    Ok(())
}

/// The project file as every computer shares it: no paths (each file's name
/// instead), no current version, no engine version.
fn shared_doc(file: &ProjectFile) -> Result<Value> {
    let mut doc = serde_json::to_value(file)?;
    let Some(fields) = doc.as_object_mut() else {
        return Err(failed("project.json isn't an object"));
    };
    fields.remove("current_version");
    fields.remove("engine_version");
    if let Some(Value::Array(media)) = fields.get_mut("media") {
        for item in media.iter_mut() {
            if let Some(item) = item.as_object_mut() {
                let name = item
                    .remove("path")
                    .and_then(|p| p.as_str().map(file_name))
                    .unwrap_or_default();
                item.insert("name".into(), Value::String(name));
            }
        }
    }
    Ok(doc)
}

pub(crate) fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn pick(local: Option<&Value>, remote: Option<&Value>, base: Option<&Value>) -> Option<Value> {
    if local != base {
        local.cloned()
    } else {
        remote.cloned()
    }
}

/// Files from both (by id), and for everything else whichever changed since `base`.
fn merge_doc(local: &Value, remote: &Value, base: &Value) -> Value {
    let mut out = Map::new();
    let keys: std::collections::BTreeSet<&String> = [local, remote, base]
        .iter()
        .filter_map(|v| v.as_object())
        .flat_map(|o| o.keys())
        .collect();
    for key in keys {
        if key == "media" {
            continue;
        }
        if let Some(v) = pick(local.get(key), remote.get(key), base.get(key)) {
            out.insert(key.clone(), v);
        }
    }
    let items = |v: &Value| -> Vec<Value> {
        v.get("media")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let id_of = |v: &Value| v.get("id").and_then(Value::as_str).map(String::from);
    let (mine, theirs, was) = (items(local), items(remote), items(base));
    let find = |list: &[Value], id: &str| {
        list.iter()
            .find(|m| id_of(m).as_deref() == Some(id))
            .cloned()
    };
    let mut media = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in mine.iter().chain(theirs.iter()) {
        let Some(id) = id_of(item) else { continue };
        if !seen.insert(id.clone()) {
            continue;
        }
        let picked = pick(
            find(&mine, &id).as_ref(),
            find(&theirs, &id).as_ref(),
            find(&was, &id).as_ref(),
        )
        .or_else(|| find(&theirs, &id));
        if let Some(m) = picked {
            media.push(m);
        }
    }
    out.insert("media".into(), Value::Array(media));
    Value::Object(out)
}

/// Puts a shared project file into this computer's: its own paths kept, and
/// a file new from another computer given a path in the project's folder
/// (where it's downloaded), named as it was there.
fn apply_doc(p: &mut Project, doc: &Value) -> Result<Vec<String>> {
    let mut file = serde_json::to_value(&p.file)?;
    let Some(fields) = file.as_object_mut() else {
        return Err(failed("project.json isn't an object"));
    };
    let Some(shared) = doc.as_object() else {
        return Ok(Vec::new());
    };
    for (key, value) in shared {
        if key != "media" && key != "format_version" {
            fields.insert(key.clone(), value.clone());
        }
    }
    let theirs_format = shared
        .get("format_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if theirs_format > u64::from(crate::project::FORMAT_VERSION) {
        return Err(conflict(format!(
            "another computer saved this project in format version {theirs_format}, but this engine only understands up to {}. Update DenkoCut.",
            crate::project::FORMAT_VERSION
        )));
    }
    let mine_format = fields
        .get("format_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    fields.insert(
        "format_version".into(),
        json!(mine_format.max(theirs_format)),
    );
    let mut added = Vec::new();
    let mut taken: Vec<String> = p.file.media.iter().map(|m| m.path.to_lowercase()).collect();
    let mut media = Vec::new();
    for item in shared
        .get("media")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let mut item = item;
        let Some(obj) = item.as_object_mut() else {
            continue;
        };
        let name = obj
            .remove("name")
            .and_then(|n| n.as_str().map(String::from))
            .unwrap_or_default();
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let path = match p.file.media.iter().find(|m| m.id == id) {
            Some(mine) => mine.path.clone(),
            None => {
                let path = free_name(&p.root, &name, &taken);
                taken.push(path.to_lowercase());
                added.push(id.clone());
                path
            }
        };
        obj.insert("path".into(), Value::String(path));
        let parsed: MediaItem = serde_json::from_value(item)?;
        media.push(parsed);
    }
    fields.insert("media".into(), serde_json::to_value(&media)?);
    p.file = serde_json::from_value(file)?;
    p.save()?;
    Ok(added)
}

fn free_name(root: &Path, name: &str, taken: &[String]) -> String {
    let safe: String = file_name(name)
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let safe = if safe.trim().is_empty() || safe.starts_with('.') {
        format!("footage{safe}")
    } else {
        safe
    };
    let (stem, ext) = match safe.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (safe.clone(), String::new()),
    };
    (1..)
        .map(|n| {
            if n == 1 {
                safe.clone()
            } else {
                format!("{stem} ({n}){ext}")
            }
        })
        .find(|candidate| {
            !taken.contains(&candidate.to_lowercase()) && !root.join(candidate).exists()
        })
        .unwrap_or(safe)
}

fn small_files(dir: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut out = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(dir.join("index")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let synced = (name.starts_with("transcript-") || name.starts_with("pauses-"))
                && name.ends_with(".json");
            if synced && entry.path().is_file() {
                out.insert(format!("index/{name}"), entry.path());
            }
        }
    }
    if dir.join("notes.md").is_file() {
        out.insert("notes.md".into(), dir.join("notes.md"));
    }
    Ok(out)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    /// History lines sent and taken.
    pub sent: usize,
    pub received: usize,
    /// Versions whose unsent changes moved into a new one, because another
    /// computer changed or holds them: `{from, to}`.
    pub moved: Vec<Value>,
    /// Files that arrived from another computer, by id (their footage comes with `footage`).
    pub new_media: Vec<String>,
    /// Small files sent and taken.
    pub files_sent: usize,
    pub files_received: usize,
    pub holds: Vec<Hold>,
    pub footage_sent: Vec<String>,
    pub footage_received: Vec<String>,
    /// Footage that couldn't sync yet, each with why.
    pub footage_waiting: Vec<String>,
    /// Footage files to upload or download: `--footage` moves them.
    pub footage_pending: usize,
}

/// Footage waits for `sync_footage`, which runs apart so a long upload never
/// holds up the edit. When nothing changed on either side since the last
/// sync, that's one call.
pub fn sync_edit(project: &Path, progress: &dyn Fn(&str)) -> Result<Report> {
    let cloud = Cloud::new()?;
    let mut p = Project::open(project)?;
    if !p.shared_across_computers() {
        return Err(conflict(
            "sync isn't on for this project. Turn it on in the app (`sync --on`).",
        ));
    }
    let _lock = p.write_lock()?;
    p.reload_file()?;
    let mut state = start(&p)?;
    let base = format!("/v1/projects/{}/sync", segment(&state.key));
    let mut report = Report::default();

    progress("Checking the project in the cloud …");
    if state.last.is_some() {
        let remote = match cloud.call("GET", &base, None) {
            Err(e) if e.code() == crate::error::Code::NotFound => {
                fs::remove_file(state_path(&p.dir))?;
                return Err(conflict(
                    "this project was taken out of the cloud from another computer. Turn sync on again in the app to put this copy back.",
                ));
            }
            Err(e) => return Err(e),
            Ok((_, remote)) => remote,
        };
        if unchanged(&p, &state, &remote)? {
            state.holds = serde_json::from_value(remote["holds"].clone()).unwrap_or_default();
            state.last = Some(now());
            report.holds = state.holds.clone();
            report.footage_pending = footage_pending(&p, &remote);
            write_state(&p.dir, &state)?;
            return Ok(report);
        }
    }
    let (_, joined) = cloud.call("PUT", &base, Some(&json!({ "syncId": state.sync_id })))?;
    if joined.pointer("/error/code").is_some() {
        return Err(conflict(
            joined
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("this project can't sync under its name")
                .to_string(),
        ));
    }

    // The project file first: lines may name files it adds.
    let mut remote = joined;
    for _ in 0..4 {
        let rev = remote["rev"].as_u64().unwrap_or(0);
        if rev != state.rev {
            let merged = merge_doc(&shared_doc(&p.file)?, &remote["doc"], &state.doc);
            report.new_media.extend(apply_doc(&mut p, &merged)?);
            state.doc = remote["doc"].clone();
            state.rev = rev;
        }
        let mine = shared_doc(&p.file)?;
        if mine == state.doc {
            break;
        }
        let (status, answer) = cloud.call(
            "PUT",
            &format!("{base}/doc"),
            Some(&json!({ "rev": state.rev, "doc": mine })),
        )?;
        if status != 409 {
            state.rev = answer["rev"].as_u64().unwrap_or(state.rev + 1);
            state.doc = mine;
            break;
        }
        remote = answer;
    }

    progress("Sending changes …");
    let mut lines = read_lines(&p.dir)?;
    let mut rewritten = false;
    let tag = crate::project::computer_tag()?;
    loop {
        let own = own_lines(&lines)?;
        let mut clash: Option<(String, Vec<usize>)> = None;
        for (version, indexes) in &own {
            let mut count = state
                .counts
                .get(version)
                .copied()
                .unwrap_or(0)
                .min(indexes.len());
            while count < indexes.len() {
                let batch: Vec<&String> = indexes[count..]
                    .iter()
                    .take(PUSH_BATCH)
                    .map(|&n| &lines[n])
                    .collect();
                let body = json!({ "computer": state.replica, "version": version, "base": count, "lines": batch });
                let (status, answer) = cloud.call("POST", &format!("{base}/push"), Some(&body))?;
                if status == 409 {
                    clash = Some((version.clone(), indexes[count..].to_vec()));
                    break;
                }
                count += batch.len();
                report.sent += batch.len();
                state.counts.insert(version.clone(), count);
                let _ = answer;
            }
            if clash.is_some() {
                break;
            }
        }
        let Some((version, unsent)) = clash else {
            break;
        };
        // Someone else changed or holds it: keep these changes in a version of their own.
        let parsed: Vec<versions::Line> = lines
            .iter()
            .map(|l| versions::parse_line(l))
            .collect::<serde_json::Result<_>>()?;
        let list = versions::list(&parsed, p.current_version());
        let id = versions::next_id(&list, Some(&tag));
        let name = format!("{}, your changes", versions::find(&list, &version)?.name);
        move_to_new_version(&mut lines, &version, &unsent, &id, &name, now())?;
        rewritten = true;
        if p.current_version() == version {
            p.file.current_version = Some(id.clone());
            p.save()?;
        }
        report.moved.push(json!({ "from": version, "to": id }));
    }
    if rewritten {
        let mut text = lines.join("\n");
        text.push('\n');
        write_atomic(&p.dir.join("history.jsonl"), text.as_bytes())?;
    }

    progress("Taking changes from other computers …");
    let mut appended = Vec::new();
    loop {
        let own = own_lines(&lines)?;
        let have: BTreeMap<&String, usize> = own.iter().map(|(v, i)| (v, i.len())).collect();
        let (_, answer) = cloud.call(
            "POST",
            &format!("{base}/pull"),
            Some(&json!({ "have": have })),
        )?;
        let mut pulled = Vec::new();
        if let Some(versions) = answer["versions"].as_object() {
            for (version, got) in versions {
                let from = got["from"].as_u64().unwrap_or(0) as usize;
                if from != have.get(version).copied().unwrap_or(0) {
                    continue;
                }
                let new: Vec<String> = got["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l["line"].as_str().map(String::from))
                    .collect();
                for line in &new {
                    versions::parse_line(line).map_err(|e| {
                        failed(format!("a history line from the cloud isn't valid: {e}"))
                    })?;
                }
                report.received += new.len();
                state.counts.insert(version.clone(), from + new.len());
                pulled.push((version.clone(), new));
            }
        }
        for (_, new) in in_history_order(pulled) {
            lines.extend(new.iter().cloned());
            appended.extend(new);
        }
        state.holds = serde_json::from_value(answer["holds"].clone()).unwrap_or_default();
        if answer["more"].as_bool() != Some(true) {
            break;
        }
    }
    if !appended.is_empty() {
        let mut text = String::new();
        for line in &appended {
            text.push_str(line);
            text.push('\n');
        }
        let path = p.dir.join("history.jsonl");
        let needs_newline = fs::read(&path)
            .map(|b| !b.is_empty() && b.last() != Some(&b'\n'))
            .unwrap_or(false);
        let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
        if needs_newline {
            f.write_all(b"\n")?;
        }
        f.write_all(text.as_bytes())?;
    }

    progress("Syncing transcripts and notes …");
    let (_, now_remote) = cloud.call("GET", &base, None)?;
    let theirs: BTreeMap<String, String> = now_remote["files"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, v)| Some((name.clone(), v["hash"].as_str()?.to_string())))
        .collect();
    let mine = small_files(&p.dir)?;
    let names: std::collections::BTreeSet<String> =
        mine.keys().chain(theirs.keys()).cloned().collect();
    for name in names {
        let bytes = mine.get(&name).map(fs::read).transpose()?;
        let local = bytes.as_deref().map(sha256);
        let remote = theirs.get(&name).cloned();
        let last = state.files.get(&name).cloned();
        if local.is_some() && local == remote {
            state.files.insert(name, local.unwrap_or_default());
        } else if let (Some(hash), Some(bytes)) = (
            local.as_ref().filter(|h| Some(*h) != last.as_ref()),
            bytes.as_ref(),
        ) {
            let body = json!({ "name": name, "hash": hash, "data": base64::engine::general_purpose::STANDARD.encode(bytes) });
            cloud.call("PUT", &format!("{base}/files"), Some(&body))?;
            report.files_sent += 1;
            state.files.insert(name, hash.clone());
        } else if let Some(hash) = remote {
            let (_, got) = cloud.call(
                "GET",
                &format!("{base}/files?name={}", segment(&name)),
                None,
            )?;
            let data = got["data"]
                .as_str()
                .ok_or_else(|| failed(format!("the cloud sent {name} without its contents")))?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| failed(format!("{name} from the cloud isn't readable: {e}")))?;
            if sha256(&bytes) != hash {
                return Err(failed(format!("{name} didn't arrive whole. Sync again.")));
            }
            let path = p.dir.join(&name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            write_atomic(&path, &bytes)?;
            report.files_received += 1;
            state.files.insert(name, hash);
        }
    }

    state.last = Some(now());
    report.holds = state.holds.clone();
    write_state(&p.dir, &state)?;
    p.reload_file()?;
    p.write_edit_cache()?;
    report.footage_pending = footage_pending(&p, &now_remote);
    Ok(report)
}

fn unchanged(p: &Project, state: &State, remote: &Value) -> Result<bool> {
    if remote["rev"].as_u64() != Some(state.rev) || shared_doc(&p.file)? != state.doc {
        return Ok(false);
    }
    let counts: BTreeMap<String, usize> =
        serde_json::from_value(remote["counts"].clone()).unwrap_or_default();
    let own: BTreeMap<String, usize> = own_lines(&read_lines(&p.dir)?)?
        .into_iter()
        .map(|(v, i)| (v, i.len()))
        .collect();
    if counts != state.counts || own != state.counts {
        return Ok(false);
    }
    let theirs: BTreeMap<String, String> = remote["files"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, v)| Some((name.clone(), v["hash"].as_str()?.to_string())))
        .collect();
    let mut mine = BTreeMap::new();
    for (name, path) in small_files(&p.dir)? {
        mine.insert(name, sha256(&fs::read(path)?));
    }
    Ok(theirs == state.files && mine == state.files)
}

/// Older engines made shorter fingerprints.
fn syncable(fingerprint: &str) -> bool {
    fingerprint.len() == 24
        && fingerprint
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn stored(remote: &Value) -> Vec<&str> {
    remote["footage"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn footage_pending(p: &Project, remote: &Value) -> usize {
    let stored = stored(remote);
    p.file
        .media
        .iter()
        .filter(|item| syncable(&item.fingerprint))
        .filter(|item| {
            let there = stored.contains(&item.fingerprint.as_str());
            if p.media_path(item).is_file() {
                !there
            } else {
                there && !PathBuf::from(&item.path).is_absolute()
            }
        })
        .count()
}

/// Before sync is turned on: how much of this project's footage would upload
/// (the account may store some already), and the account's storage.
pub fn upload_preview(p: &Project) -> Result<Value> {
    let cloud = Cloud::new()?;
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    for item in &p.file.media {
        let path = p.media_path(item);
        if syncable(&item.fingerprint) && path.is_file() {
            sizes.insert(item.fingerprint.clone(), fs::metadata(&path)?.len());
        }
    }
    let fingerprints: Vec<&String> = sizes.keys().collect();
    let (_, answer) = cloud.call(
        "POST",
        "/v1/sync/check",
        Some(&json!({ "fingerprints": fingerprints })),
    )?;
    let known: Vec<&str> = answer["known"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let new: Vec<u64> = sizes
        .iter()
        .filter(|(f, _)| !known.contains(&f.as_str()))
        .map(|(_, &size)| size)
        .collect();
    Ok(json!({
        "dry_run": true,
        "would_upload": { "files": new.len(), "bytes": new.iter().sum::<u64>() },
        "storage": { "used": answer["storage"]["used"], "quota": answer["storage"]["quota"] },
    }))
}

/// `folder` must be new or empty.
pub fn open(
    tools: &crate::tools::Tools,
    folder: &Path,
    key: &str,
    progress: &dyn Fn(&str),
) -> Result<Report> {
    let cloud = Cloud::new()?;
    let (_, found) = cloud.call("GET", &format!("/v1/projects/{}/sync", segment(key)), None)?;
    let sync_id = found["syncId"]
        .as_str()
        .ok_or_else(|| failed("the cloud didn't say which project this is"))?
        .to_string();
    let (mut p, _) = Project::init(tools, folder, true, true, progress)?;
    p.share_across_computers()?;
    // A new copy has nothing of its own yet: the cloud's project file is it.
    apply_doc(&mut p, &found["doc"])?;
    let state = State {
        key: key.to_string(),
        sync_id,
        replica: random_id(12),
        rev: found["rev"].as_u64().unwrap_or(0),
        doc: found["doc"].clone(),
        ..State::default()
    };
    write_state(&p.dir, &state)?;
    let mut report = sync_edit(folder, progress)?;
    sync_footage(folder, &mut report, progress)?;
    report.new_media = p.file.media.iter().map(|m| m.id.clone()).collect();
    Ok(report)
}

/// From what this computer knows (nothing goes online).
pub fn status(p: &Project) -> Result<Value> {
    let Some(state) = read_state(&p.dir)? else {
        return Ok(Value::Null);
    };
    let lines = read_lines(&p.dir)?;
    let waiting: usize = own_lines(&lines)?
        .iter()
        .map(|(v, i)| {
            i.len()
                .saturating_sub(state.counts.get(v).copied().unwrap_or(0))
        })
        .sum();
    let now = seconds_now();
    let holds: Vec<Value> = state
        .holds
        .iter()
        .filter(|h| h.computer != state.replica && h.until > now)
        .map(|h| json!({ "version": h.version, "user": { "name": h.user.name }, "until": h.until }))
        .collect();
    Ok(json!({ "key": state.key, "last": state.last, "waiting": waiting, "holds": holds }))
}

/// Uploads and downloads carry on where an interrupted run stopped. One run
/// at a time per project: its own lock, not the history's, so the edit goes
/// on syncing meanwhile.
pub fn sync_footage(project: &Path, report: &mut Report, progress: &dyn Fn(&str)) -> Result<()> {
    let cloud = Cloud::new()?;
    let p = Project::open(project)?;
    let state = read_state(&p.dir)?.ok_or_else(|| conflict("sync isn't on for this project."))?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_path(&p.dir).with_file_name("footage.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            report
                .footage_waiting
                .push("another sync on this computer is moving this project's footage".into());
            return Ok(());
        }
        Err(fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    let base = format!("/v1/projects/{}/sync", segment(&state.key));
    let (_, remote) = cloud.call("GET", &base, None)?;
    let stored = stored(&remote);
    for item in &p.file.media {
        let path = p.media_path(item);
        let name = file_name(&item.path);
        if !syncable(&item.fingerprint) {
            report.footage_waiting.push(format!(
                "{name}: added by an older DenkoCut; add it again to sync it"
            ));
        } else if path.is_file() {
            if stored.contains(&item.fingerprint.as_str()) {
                continue;
            }
            if crate::project::fingerprint(&path)? != item.fingerprint {
                report
                    .footage_waiting
                    .push(format!("{name}: the file changed since it was added"));
                continue;
            }
            upload(&cloud, &base, &path, &item.fingerprint, &name, progress)?;
            report.footage_sent.push(name);
        } else if !stored.contains(&item.fingerprint.as_str()) {
            report
                .footage_waiting
                .push(format!("{name}: not uploaded from another computer yet"));
        } else if PathBuf::from(&item.path).is_absolute() {
            // Its own computer keeps it outside the folder (a drive not plugged in, say).
            report
                .footage_waiting
                .push(format!("{name}: missing at {}", path.display()));
        } else {
            download(&cloud, &base, &path, &item.fingerprint, &name, progress)?;
            report.footage_received.push(name);
        }
    }
    // Everything it could move moved; the rest is in `footage_waiting`.
    report.footage_pending = 0;
    Ok(())
}

fn percent(progress: &dyn Fn(&str), verb: &str, name: &str, done: u64, size: u64, last: &mut u64) {
    let tenth = done.saturating_mul(10) / size.max(1);
    if tenth > *last {
        *last = tenth;
        progress(&format!("{verb} {name}: {}%", tenth * 10));
    }
}

fn upload(
    cloud: &Cloud,
    base: &str,
    path: &Path,
    fp: &str,
    name: &str,
    progress: &dyn Fn(&str),
) -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let size = fs::metadata(path)?.len();
    let start = json!({ "fingerprint": fp, "size": size, "name": name });
    let (_, answer) = cloud.call("POST", &format!("{base}/footage"), Some(&start))?;
    if answer["state"] == "stored" {
        return Ok(());
    }
    let part_size = answer["partSize"]
        .as_u64()
        .filter(|&n| n > 0)
        .ok_or_else(|| failed("the cloud didn't say how to upload"))?;
    let count = size.div_ceil(part_size);
    let mut done: BTreeMap<u64, String> = answer["done"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["part"].as_u64()?, p["etag"].as_str()?.to_string())))
        .collect();
    let todo: Vec<u64> = (1..=count).filter(|n| !done.contains_key(n)).collect();
    let mut file = fs::File::open(path)?;
    let mut last = 0;
    for batch in todo.chunks(50) {
        let (_, signed) = cloud.call(
            "POST",
            &format!("{base}/footage/{fp}/parts"),
            Some(&json!({ "parts": batch })),
        )?;
        for &part in batch {
            let url = signed["urls"][part.to_string()]
                .as_str()
                .ok_or_else(|| failed("the cloud didn't give an upload address"))?;
            let offset = (part - 1) * part_size;
            let mut bytes = vec![0u8; part_size.min(size - offset) as usize];
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut bytes)?;
            let response = agent().put(url).send(&bytes[..]).map_err(|e| {
                failed(format!(
                    "uploading {name} stopped: {e}. Sync again to carry on."
                ))
            })?;
            let etag = response
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| failed("the cloud's storage didn't confirm a part"))?;
            done.insert(part, etag.to_string());
            percent(
                progress,
                "Uploading",
                name,
                (done.len() as u64 * part_size).min(size),
                size,
                &mut last,
            );
        }
    }
    let parts: Vec<Value> = done
        .iter()
        .map(|(part, etag)| json!({ "part": part, "etag": etag }))
        .collect();
    cloud.call(
        "POST",
        &format!("{base}/footage/{fp}/done"),
        Some(&json!({ "parts": parts })),
    )?;
    Ok(())
}

fn download(
    cloud: &Cloud,
    base: &str,
    path: &Path,
    fp: &str,
    name: &str,
    progress: &dyn Fn(&str),
) -> Result<()> {
    use std::io::Read;
    let (_, answer) = cloud.call("GET", &format!("{base}/footage/{fp}"), None)?;
    let url = answer["url"]
        .as_str()
        .ok_or_else(|| failed("the cloud didn't give a download address"))?;
    let size = answer["size"].as_u64().unwrap_or(0);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Downloaded beside the file and renamed once whole and checked.
    // A fixed name, so a later run carries on from it.
    let partial = path.with_file_name(format!(".{name}.denkocut-download"));
    let had = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
    let mut request = agent().get(url);
    if had > 0 && had < size {
        request = request.header("Range", format!("bytes={had}-"));
    }
    let mut response = request.call().map_err(|e| {
        failed(format!(
            "downloading {name} stopped: {e}. Sync again to carry on."
        ))
    })?;
    let resumed = response.status().as_u16() == 206;
    let mut out = OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(&partial)?;
    let mut done = if resumed { had } else { 0 };
    let mut reader = response.body_mut().with_config().reader();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut last = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            failed(format!(
                "downloading {name} stopped: {e}. Sync again to carry on."
            ))
        })?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        percent(progress, "Downloading", name, done, size, &mut last);
    }
    out.flush()?;
    drop(out);
    if fs::metadata(&partial)?.len() != size || crate::project::fingerprint(&partial)? != fp {
        let _ = fs::remove_file(&partial);
        return Err(failed(format!(
            "{name} didn't arrive whole. Sync again to download it again."
        )));
    }
    fs::rename(&partial, path)?;
    Ok(())
}

/// Takes the project out of the cloud, for every computer, with the footage
/// no other project uses. Each computer's own copy stays.
pub fn remove(project: &Path, dry_run: bool) -> Result<Value> {
    let cloud = Cloud::new()?;
    let p = Project::open(project)?;
    let state = read_state(&p.dir)?.ok_or_else(|| conflict("sync isn't on for this project."))?;
    let base = format!("/v1/projects/{}/sync", segment(&state.key));
    let (_, remote) = cloud.call("GET", &base, None)?;
    let footage = remote["footage"].as_array().map_or(0, Vec::len);
    if dry_run {
        return Ok(
            json!({ "dry_run": true, "would_remove": { "key": state.key, "footage_files": footage } }),
        );
    }
    cloud.call("DELETE", &base, None)?;
    fs::remove_file(state_path(&p.dir))?;
    Ok(json!({ "removed": { "key": state.key, "footage_files": footage } }))
}

/// Answers who holds the version afterwards: someone else when they're editing it.
pub fn hold(project: &Path, version: &str, release: bool) -> Result<Option<Hold>> {
    let cloud = Cloud::new()?;
    let p = Project::open(project)?;
    let mut state =
        read_state(&p.dir)?.ok_or_else(|| conflict("sync isn't on for this project."))?;
    let path = format!(
        "/v1/projects/{}/sync/holds/{}",
        segment(&state.key),
        segment(version)
    );
    // Still held here for more than half its time: nothing to renew yet.
    if !release {
        if let Some(mine) = state.holds.iter().find(|h| {
            h.version == version
                && h.computer == state.replica
                && h.until > seconds_now() + RENEW_WHEN_LEFT
        }) {
            return Ok(Some(mine.clone()));
        }
    }
    state.holds.retain(|h| h.version != version);
    let held = if release {
        cloud.call(
            "DELETE",
            &format!("{path}?computer={}", segment(&state.replica)),
            None,
        )?;
        None
    } else {
        let (status, answer) =
            cloud.call("PUT", &path, Some(&json!({ "computer": state.replica })))?;
        let hold: Hold = serde_json::from_value(if status == 409 {
            answer["holder"].clone()
        } else {
            answer["hold"].clone()
        })?;
        state.holds.push(hold.clone());
        Some(hold)
    };
    write_state(&p.dir, &state)?;
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn propose(id: &str, version: &str) -> String {
        let event = Event::Propose {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
            reason: String::new(),
            operation: Box::new(crate::model::Operation::SetClipOrder { order: vec![] }),
        };
        versions::line_text(&event, version).unwrap()
    }
    fn fork(id: &str, from: &str, copies: usize) -> String {
        let event = Event::Fork {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
            name: id.into(),
            from: from.into(),
            lines: Some(copies),
        };
        versions::line_text(&event, id).unwrap()
    }
    fn ids(lines: &[String], version: &str) -> Vec<String> {
        let parsed: Vec<versions::Line> = lines
            .iter()
            .map(|l| versions::parse_line(l).unwrap())
            .collect();
        versions::events(&parsed, version)
            .unwrap()
            .iter()
            .map(|e| e.id().to_string())
            .collect()
    }

    #[test]
    fn changes_another_computer_beat_us_to_move_into_a_version_of_their_own() {
        // p1 synced; p2 and p3 made here on Main, and alt1 copied from Main after p2.
        let mut lines = vec![
            propose("p1", "main"),
            propose("p2-aaaaaa", "main"),
            fork("alt1-aaaaaa", "main", 2),
            propose("p4-aaaaaa", "alt1-aaaaaa"),
            propose("p3-aaaaaa", "main"),
        ];
        let unsent = [1, 4];
        move_to_new_version(
            &mut lines,
            "main",
            &unsent,
            "alt2-aaaaaa",
            "Main, your changes",
            String::new(),
        )
        .unwrap();
        assert_eq!(ids(&lines, "main"), ["p1"]);
        assert_eq!(ids(&lines, "alt2-aaaaaa"), ["p1", "p2-aaaaaa", "p3-aaaaaa"]);
        assert_eq!(ids(&lines, "alt1-aaaaaa"), ["p1", "p2-aaaaaa", "p4-aaaaaa"]);
        lines.push(propose("p2-bbbbbb", "main"));
        assert_eq!(ids(&lines, "main"), ["p1", "p2-bbbbbb"]);
        assert_eq!(ids(&lines, "alt2-aaaaaa"), ["p1", "p2-aaaaaa", "p3-aaaaaa"]);
    }

    #[test]
    fn a_version_copied_before_sync_keeps_its_changes_on_the_next_computer() {
        let old_fork = serde_json::to_string(&Event::Fork {
            id: "alt1".into(),
            time: String::new(),
            author: Author::human(),
            name: "Shorter cut".into(),
            from: "main".into(),
            lines: None,
        })
        .unwrap();
        let pulled = vec![
            ("alt1".to_string(), vec![propose("p2", "alt1")]),
            ("main".to_string(), vec![propose("p1", "main"), old_fork]),
        ];
        let lines: Vec<String> = in_history_order(pulled)
            .into_iter()
            .flat_map(|(_, new)| new)
            .collect();
        assert_eq!(ids(&lines, "alt1"), ["p1", "p2"]);
    }

    #[test]
    fn the_project_file_takes_whichever_side_changed_and_files_from_both() {
        let base = json!({ "name": "talk", "targets": ["a"], "media": [{ "id": "m1", "name": "a.mp4", "fingerprint": "1" }] });
        let local = json!({ "name": "talk", "targets": ["a", "b"], "media": [
            { "id": "m1", "name": "a.mp4", "fingerprint": "1" },
            { "id": "m2-aaaaaa", "name": "b.mp4", "fingerprint": "2" }] });
        let remote = json!({ "name": "Talk v2", "targets": ["a"], "agents_see_stills": false, "media": [
            { "id": "m1", "name": "a.mp4", "fingerprint": "1", "starts_left_out": true },
            { "id": "m2-bbbbbb", "name": "c.mp4", "fingerprint": "3" }] });
        let merged = merge_doc(&local, &remote, &base);
        assert_eq!(merged["name"], "Talk v2");
        assert_eq!(merged["targets"], json!(["a", "b"]));
        assert_eq!(merged["agents_see_stills"], false);
        let media: Vec<&str> = merged["media"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(media, ["m1", "m2-aaaaaa", "m2-bbbbbb"]);
        assert_eq!(merged["media"][0]["starts_left_out"], true);
    }

    #[test]
    fn footage_from_another_computer_gets_a_free_name_in_the_folder() {
        let root = std::env::temp_dir().join(format!("denkocut-sync-names-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("take.mp4"), b"x").unwrap();
        assert_eq!(
            free_name(&root, "C:\\Users\\sam\\take.mp4", &[]),
            "take (2).mp4"
        );
        assert_eq!(
            free_name(&root, "intro.mov", &["intro.mov".into()]),
            "intro (2).mov"
        );
        assert_eq!(free_name(&root, "a:b?.mp4", &[]), "a_b_.mp4");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_key_is_sent_as_one_path_segment() {
        assert_eq!(segment("founder update/é"), "founder%20update%2F%C3%A9");
    }
}
