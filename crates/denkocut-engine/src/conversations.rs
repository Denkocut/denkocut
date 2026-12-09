// SPDX-License-Identifier: AGPL-3.0-only
//! Conversations aren't edit content, so their times are wall-clock times.
//! Entries with a field named like a key or token are refused, so no key is
//! ever written to the project.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agents;
use crate::commands::{Command, Ctx};
use crate::error::{conflict, failed, invalid, not_found, Result};
use crate::project::Project;
use crate::util::{now, write_json};

const DIR: &str = "conversations";
const INDEX: &str = "index.json";
pub const MAX_APPEND_BYTES: usize = 1_000_000;
const MAX_TITLE_CHARS: usize = 200;
const MAX_SLUG_CHARS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Summary {
    id: String,
    #[serde(default)]
    title: String,
    created: String,
    updated: String,
    #[serde(default)]
    entries: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Index {
    /// The number of the next new conversation's id, so ids are never reused.
    #[serde(default = "one")]
    next: u64,
    #[serde(default)]
    conversations: Vec<Summary>,
}

fn one() -> u64 {
    1
}

/// What `conversation` does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum ConversationAction {
    #[default]
    List,
    Read,
    Append,
    Rename,
    Delete,
}

/// A person's conversations with one agent, saved in the project (the desktop app keeps its agent column here; agents rarely need this). "list" (the default) gives `{conversations: [{id, title, created, updated, entries}]}`, newest first (`entries` is how many); "read" gives `{id, title, entries: [...]}` for --id; "append" adds --entries (a JSON array of objects, at most 1 MB, none with a field named like a key or token) to --id, or starts a new conversation without --id, and gives its summary (`result.id`); "rename" sets --id's --title; "delete" deletes --id for good. Ids are "c1", "c2", ... per agent and never reused.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ConversationCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The agent's slug, as `agent` lists it (e.g. claude-b-roll).
    #[arg(long)]
    pub agent: String,
    /// "list" (the default), "read", "append", "rename" or "delete".
    #[arg(long, value_enum, default_value = "list")]
    #[serde(default)]
    pub action: ConversationAction,
    /// The conversation, e.g. c2. Needed for read, rename and delete; append without it starts a new one.
    #[arg(long)]
    #[serde(default)]
    pub id: Option<String>,
    /// For append: the entries, a JSON array of objects (a JSON caller may pass the array itself).
    #[arg(long)]
    #[serde(default, deserialize_with = "json_text")]
    #[schemars(schema_with = "array_or_text")]
    pub entries: Option<String>,
    /// For rename, or append: the conversation's title (up to 200 characters).
    #[arg(long)]
    #[serde(default)]
    pub title: Option<String>,
}

/// Entries as JSON text, from a JSON array or a string holding one.
fn json_text<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s),
        Some(other) => Some(other.to_string()),
    })
}

fn array_or_text(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [{ "type": "array", "items": { "type": "object" } }, { "type": "string" }]
    })
}

/// A slug as the engine makes them (agents.rs), so it's one plain folder name.
fn valid_slug(slug: &str) -> Result<&str> {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let device = |s: &str| {
        RESERVED.contains(&s)
            || ["com", "lpt"].iter().any(|p| {
                s.strip_prefix(p)
                    .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
            })
    };
    if slug.is_empty()
        || slug.chars().count() > MAX_SLUG_CHARS
        || agents::slug(slug) != slug
        || device(slug)
    {
        return Err(invalid(format!(
            "'{slug}' isn't an agent's slug: use the one `agent` lists, such as claude-b-roll (lower case letters, digits, '-' and '_')"
        )));
    }
    Ok(slug)
}

fn id_number(id: &str) -> Option<u64> {
    let n: u64 = id.strip_prefix('c')?.parse().ok()?;
    (format!("c{n}") == id && n > 0).then_some(n)
}

fn valid_id(id: Option<&str>) -> Result<&str> {
    let id = id.ok_or_else(|| invalid("give the conversation's --id, e.g. c1"))?;
    if id_number(id).is_none() {
        return Err(invalid(format!(
            "'{id}' isn't a conversation id: they're c1, c2, ..."
        )));
    }
    Ok(id)
}

fn valid_title(title: &str) -> Result<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(invalid(format!(
            "a title is at most {MAX_TITLE_CHARS} characters"
        )));
    }
    Ok(title)
}

fn secret_name(name: &str) -> bool {
    let n = name.to_lowercase().replace('-', "_");
    const NAMES: [&str; 12] = [
        "api_key",
        "apikey",
        "x_api_key",
        "authorization",
        "token",
        "access_token",
        "refresh_token",
        "id_token",
        "bearer",
        "password",
        "secret",
        "client_secret",
    ];
    NAMES.contains(&n.as_str()) || n.ends_with("_api_key") || n.ends_with("_secret")
}

fn secret_field(v: &Value) -> Option<&str> {
    match v {
        Value::Object(map) => map.iter().find_map(|(k, v)| {
            if secret_name(k) {
                Some(k.as_str())
            } else {
                secret_field(v)
            }
        }),
        Value::Array(items) => items.iter().find_map(secret_field),
        _ => None,
    }
}

fn parse_entries(text: Option<&str>) -> Result<Vec<String>> {
    let text = text.ok_or_else(|| invalid("give the --entries to append, a JSON array"))?;
    if text.len() > MAX_APPEND_BYTES {
        return Err(invalid(format!(
            "append at most {} KB of entries at a time; this is {} KB",
            MAX_APPEND_BYTES / 1000,
            text.len().div_ceil(1000)
        )));
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|e| invalid(format!("--entries isn't valid JSON: {e}")))?;
    let Value::Array(items) = value else {
        return Err(invalid("--entries is a JSON array of objects"));
    };
    if items.is_empty() {
        return Err(invalid("give at least one entry to append"));
    }
    if items.iter().any(|e| !e.is_object()) {
        return Err(invalid("each entry is a JSON object"));
    }
    if let Some(field) = items.iter().find_map(secret_field) {
        return Err(invalid(format!(
            "an entry has a field named '{field}': keys and tokens are never saved in the project"
        )));
    }
    Ok(items.iter().map(Value::to_string).collect())
}

fn agent_dir(p: &Project, slug: &str) -> PathBuf {
    p.dir.join(DIR).join(slug)
}

/// The caller holds the history lock. A slug that isn't one plain folder
/// name (a hand-edited agents.json) deletes nothing.
pub(crate) fn delete_all(p: &Project, slug: &str) -> Result<()> {
    let Ok(slug) = valid_slug(slug) else {
        return Ok(());
    };
    match fs::remove_dir_all(agent_dir(p, slug)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn file_of(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.jsonl"))
}

fn load(dir: &Path) -> Result<Index> {
    let path = dir.join(INDEX);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            conflict(format!(
                "{} can't be read ({e}). Fix it, or move it away to start this agent's list again.",
                path.display()
            ))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index {
            next: 1,
            conversations: Vec::new(),
        }),
        Err(e) => Err(e.into()),
    }
}

/// Past every id the index gave out and every file there, so a conversation
/// is never written into another's file.
fn next_number(dir: &Path, index: &Index) -> Result<u64> {
    let mut next = index.next.max(1);
    for s in &index.conversations {
        next = next.max(id_number(&s.id).unwrap_or(0) + 1);
    }
    if dir.is_dir() {
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name().to_string_lossy().to_string();
            if let Some(n) = name.strip_suffix(".jsonl").and_then(id_number) {
                next = next.max(n + 1);
            }
        }
    }
    Ok(next)
}

fn position(index: &Index, id: &str) -> Result<usize> {
    index
        .conversations
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| not_found(format!("there's no conversation {id} with this agent")))
}

/// A torn last line (a write cut short) is dropped first, so it never runs
/// into them.
fn append_lines(path: &Path, lines: &[String]) -> Result<()> {
    if let Ok(text) = fs::read(path) {
        if !text.is_empty() && !text.ends_with(b"\n") {
            let keep = text.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
            OpenOptions::new()
                .write(true)
                .open(path)?
                .set_len(keep as u64)?;
        }
    }
    let mut text = lines.join("\n");
    text.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())?;
    Ok(())
}

/// A torn last line is left out.
fn read_entries(path: &Path) -> Result<Vec<Value>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut entries = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        match serde_json::from_str::<Value>(line) {
            Ok(v) => entries.push(v),
            Err(_) if i + 1 == lines.len() && !text.ends_with('\n') => {}
            Err(e) => {
                return Err(failed(format!(
                    "{} line {} is not valid: {e}",
                    path.display(),
                    i + 1
                )))
            }
        }
    }
    Ok(entries)
}

fn list_json(index: &Index) -> Value {
    let mut list = index.conversations.clone();
    // Newest first; the same second goes by id, newer first.
    list.sort_by(|a, b| {
        b.updated
            .cmp(&a.updated)
            .then_with(|| id_number(&b.id).cmp(&id_number(&a.id)))
    });
    json!({ "conversations": list })
}

impl Command for ConversationCmd {
    const NAME: &'static str = "conversation";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let slug = valid_slug(&self.agent)?;
        let dir = agent_dir(&p, slug);
        match self.action {
            ConversationAction::List => Ok(list_json(&load(&dir)?)),
            ConversationAction::Read => {
                let id = valid_id(self.id.as_deref())?;
                let index = load(&dir)?;
                let summary = &index.conversations[position(&index, id)?];
                let entries = read_entries(&file_of(&dir, id))?;
                Ok(json!({ "id": id, "title": summary.title, "entries": entries }))
            }
            ConversationAction::Append => {
                let lines = parse_entries(self.entries.as_deref())?;
                let title = self.title.as_deref().map(valid_title).transpose()?;
                let id = self.id.as_deref().map(|i| valid_id(Some(i))).transpose()?;
                let _lock = p.write_lock()?;
                let mut index = load(&dir)?;
                let at = match id {
                    Some(id) => position(&index, id)?,
                    None => {
                        let n = next_number(&dir, &index)?;
                        let time = now();
                        index.next = n + 1;
                        index.conversations.push(Summary {
                            id: format!("c{n}"),
                            title: String::new(),
                            created: time.clone(),
                            updated: time,
                            entries: 0,
                        });
                        index.conversations.len() - 1
                    }
                };
                fs::create_dir_all(&dir)?;
                let summary = &mut index.conversations[at];
                append_lines(&file_of(&dir, &summary.id), &lines)?;
                summary.entries += lines.len();
                summary.updated = now();
                if let Some(title) = title {
                    summary.title = title;
                }
                let out = serde_json::to_value(&*summary)?;
                write_json(&dir.join(INDEX), &index)?;
                Ok(out)
            }
            ConversationAction::Rename => {
                let id = valid_id(self.id.as_deref())?;
                let title = valid_title(
                    self.title
                        .as_deref()
                        .ok_or_else(|| invalid("give the conversation's new --title"))?,
                )?;
                let _lock = p.write_lock()?;
                let mut index = load(&dir)?;
                let at = position(&index, id)?;
                index.conversations[at].title = title;
                let out = serde_json::to_value(&index.conversations[at])?;
                write_json(&dir.join(INDEX), &index)?;
                Ok(out)
            }
            ConversationAction::Delete => {
                let id = valid_id(self.id.as_deref())?;
                let _lock = p.write_lock()?;
                let mut index = load(&dir)?;
                let at = position(&index, id)?;
                index.conversations.remove(at);
                // The index first: a conversation it doesn't list is gone,
                // even if deleting its file fails.
                write_json(&dir.join(INDEX), &index)?;
                match fs::remove_file(file_of(&dir, id)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
                Ok(json!({ "deleted": id }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::commands::run_json;
    use crate::error::Code;
    use crate::model::{default_targets, Author};
    use crate::project::ProjectFile;

    fn project(name: &str) -> Project {
        let root =
            std::env::temp_dir().join(format!("denkocut-conv-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let p = Project {
            dir: root.join(".denkocut"),
            root,
            file: ProjectFile {
                format_version: 2,
                name: name.into(),
                engine_version: crate::ENGINE_VERSION.into(),
                created: String::new(),
                media: Vec::new(),
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        p.save().unwrap();
        p
    }

    fn conv(p: &Project, mut args: Value) -> Result<Value> {
        args["project"] = json!(p.root);
        if args.get("agent").is_none() {
            args["agent"] = json!("claude");
        }
        run_json(
            "conversation",
            args,
            &Ctx::new(Author::human(), Arc::new(|_: &str| {})),
        )
    }

    fn ok(p: &Project, args: Value) -> Value {
        conv(p, args).unwrap()
    }

    fn code(r: Result<Value>) -> Code {
        r.unwrap_err().code()
    }

    fn ids(list: &Value) -> Vec<String> {
        list["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn conversations_are_appended_read_listed_renamed_and_deleted() {
        let p = project("crud");
        assert_eq!(ok(&p, json!({})), json!({ "conversations": [] }));
        assert!(!p.dir.join("conversations").exists());

        let hi = json!({ "kind": "user", "text": "Tighten the intro", "at": 1 });
        let made = ok(
            &p,
            json!({ "action": "append", "entries": [hi], "title": "Tighten  the intro" }),
        );
        assert_eq!(made["id"], "c1");
        assert_eq!(made["title"], "Tighten the intro");
        assert_eq!(made["entries"], 1);
        assert!(made["created"].as_str().unwrap().ends_with('Z'));

        // A string holding the array works too, as on the command line.
        let reply = json!({ "kind": "assistant", "text": "Done.", "at": 2, "session": "abc" });
        let more = ok(
            &p,
            json!({ "action": "append", "id": "c1", "entries": json!([reply]).to_string() }),
        );
        assert_eq!(more["entries"], 2);
        let read = ok(&p, json!({ "action": "read", "id": "c1" }));
        assert_eq!(
            read,
            json!({ "id": "c1", "title": "Tighten the intro", "entries": [hi, reply] })
        );

        ok(
            &p,
            json!({ "action": "rename", "id": "c1", "title": "Intro" }),
        );
        let list = ok(&p, json!({}));
        assert_eq!(list["conversations"][0]["title"], "Intro");
        assert_eq!(list["conversations"][0]["entries"], 2);

        assert_eq!(
            ok(&p, json!({ "action": "delete", "id": "c1" })),
            json!({ "deleted": "c1" })
        );
        assert_eq!(ok(&p, json!({})), json!({ "conversations": [] }));
        assert!(!p.dir.join("conversations/claude/c1.jsonl").exists());
        assert_eq!(
            code(conv(&p, json!({ "action": "read", "id": "c1" }))),
            Code::NotFound
        );
        let _ = fs::remove_dir_all(&p.root);
    }

    #[test]
    fn ids_go_up_per_agent_and_are_never_reused_and_the_newest_comes_first() {
        let p = project("ids");
        let entry = json!([{ "kind": "user", "text": "hi", "at": 1 }]);
        for _ in 0..3 {
            ok(&p, json!({ "action": "append", "entries": entry }));
        }
        let other = ok(
            &p,
            json!({ "agent": "codex-cuts", "action": "append", "entries": entry }),
        );
        assert_eq!(other["id"], "c1");

        ok(&p, json!({ "action": "delete", "id": "c3" }));
        let next = ok(&p, json!({ "action": "append", "entries": entry }));
        assert_eq!(next["id"], "c4");
        assert_eq!(ids(&ok(&p, json!({}))), ["c4", "c2", "c1"]);
        // c1 written to again is the newest once a second has passed.
        let index = p.dir.join("conversations/claude/index.json");
        let mut file: Index = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
        file.conversations[0].updated = "2099-01-01T00:00:00Z".into();
        write_json(&index, &file).unwrap();
        assert_eq!(ids(&ok(&p, json!({}))), ["c1", "c4", "c2"]);
        assert_eq!(ids(&ok(&p, json!({}))), ["c1", "c4", "c2"]);

        // A file left without its index entry is never written into.
        fs::write(p.dir.join("conversations/claude/c9.jsonl"), "{}\n").unwrap();
        let after = ok(&p, json!({ "action": "append", "entries": entry }));
        assert_eq!(after["id"], "c10");
        assert_eq!(
            code(conv(
                &p,
                json!({ "action": "append", "id": "c7", "entries": entry })
            )),
            Code::NotFound
        );
        let _ = fs::remove_dir_all(&p.root);
    }

    #[test]
    fn slugs_and_ids_with_path_tricks_are_refused() {
        let p = project("slugs");
        let entry = json!([{ "kind": "user", "text": "hi", "at": 1 }]);
        for bad in [
            "", "..", "../x", "a/b", "a\\b", "Claude", "-x", "x-", "a b", "c:", "con", "nul",
            "com1", "lpt9",
        ] {
            let r = conv(
                &p,
                json!({ "agent": bad, "action": "append", "entries": entry }),
            );
            assert_eq!(code(r), Code::InvalidInput, "{bad:?}");
        }
        assert_eq!(
            code(conv(&p, json!({ "agent": "x".repeat(65) }))),
            Code::InvalidInput
        );
        assert!(!p.dir.join("conversations").exists());
        // A slug the engine makes is fine, even one no agent has yet.
        ok(
            &p,
            json!({ "agent": "claude-b-roll", "action": "append", "entries": entry }),
        );
        ok(
            &p,
            json!({ "agent": "communicator_2", "action": "append", "entries": entry }),
        );

        for bad in ["", "1", "c0", "c01", "c1.jsonl", "../c1", "C1", "c-1"] {
            let r = conv(
                &p,
                json!({ "agent": "claude-b-roll", "action": "read", "id": bad }),
            );
            assert_eq!(code(r), Code::InvalidInput, "{bad:?}");
        }
        assert_eq!(
            code(conv(&p, json!({ "action": "read" }))),
            Code::InvalidInput
        );
        let _ = fs::remove_dir_all(&p.root);
    }

    #[test]
    fn entries_must_be_objects_without_keys_and_under_the_size_limit() {
        let p = project("entries");
        let refused =
            |entries: Value| code(conv(&p, json!({ "action": "append", "entries": entries })));
        assert_eq!(refused(json!([])), Code::InvalidInput);
        assert_eq!(refused(json!({ "kind": "user" })), Code::InvalidInput);
        assert_eq!(refused(json!([1, 2])), Code::InvalidInput);
        assert_eq!(refused(json!("not json")), Code::InvalidInput);
        assert_eq!(
            code(conv(&p, json!({ "action": "append" }))),
            Code::InvalidInput
        );
        for field in [
            "api_key",
            "Authorization",
            "x-api-key",
            "token",
            "ANTHROPIC_API_KEY",
            "client_secret",
        ] {
            let deep = json!([{ "kind": "step", "detail": { "request": { "headers": [{ field: "sk-..." }] } } }]);
            assert_eq!(refused(deep), Code::InvalidInput, "{field}");
        }
        let big = "x".repeat(MAX_APPEND_BYTES);
        assert_eq!(refused(json!([{ "text": big }])), Code::InvalidInput);
        assert_eq!(
            code(conv(
                &p,
                json!({ "action": "append", "entries": [{"a": 1}], "title": "x".repeat(201) })
            )),
            Code::InvalidInput
        );
        // A field that only mentions tokens is fine.
        assert!(!p.dir.join("conversations").exists());
        ok(
            &p,
            json!({ "action": "append", "entries": [{ "kind": "note", "tokens": 12, "session": "s1" }] }),
        );
        let _ = fs::remove_dir_all(&p.root);
    }

    #[test]
    fn a_torn_last_line_is_left_out_and_dropped_before_the_next_append() {
        let p = project("torn");
        ok(&p, json!({ "action": "append", "entries": [{ "n": 1 }] }));
        let file = p.dir.join("conversations/claude/c1.jsonl");
        let mut text = fs::read_to_string(&file).unwrap();
        text.push_str("{\"n\":");
        fs::write(&file, text).unwrap();
        assert_eq!(
            ok(&p, json!({ "action": "read", "id": "c1" }))["entries"],
            json!([{ "n": 1 }])
        );
        ok(
            &p,
            json!({ "action": "append", "id": "c1", "entries": [{ "n": 2 }, { "n": 3 }] }),
        );
        assert_eq!(
            ok(&p, json!({ "action": "read", "id": "c1" }))["entries"],
            json!([{ "n": 1 }, { "n": 2 }, { "n": 3 }])
        );
        let _ = fs::remove_dir_all(&p.root);
    }

    #[test]
    fn a_copy_of_the_project_keeps_its_conversations() {
        let p = project("copy");
        ok(
            &p,
            json!({ "action": "append", "entries": [{ "n": 1 }], "title": "First" }),
        );
        let to = p
            .root
            .with_file_name(format!("denkocut-conv-copy-to-{}", std::process::id()));
        let _ = fs::remove_dir_all(&to);
        let copy = p.save_copy(&to).unwrap();
        let read = ok(&copy, json!({ "action": "read", "id": "c1" }));
        assert_eq!(
            read,
            json!({ "id": "c1", "title": "First", "entries": [{ "n": 1 }] })
        );
        let _ = fs::remove_dir_all(&to);
        let _ = fs::remove_dir_all(&p.root);
    }

    #[test]
    fn rename_and_delete_need_a_conversation_that_exists() {
        let p = project("missing");
        assert_eq!(
            code(conv(
                &p,
                json!({ "action": "rename", "id": "c1", "title": "x" })
            )),
            Code::NotFound
        );
        assert_eq!(
            code(conv(&p, json!({ "action": "delete", "id": "c1" }))),
            Code::NotFound
        );
        ok(&p, json!({ "action": "append", "entries": [{ "n": 1 }] }));
        assert_eq!(
            code(conv(&p, json!({ "action": "rename", "id": "c1" }))),
            Code::InvalidInput
        );
        let _ = fs::remove_dir_all(&p.root);
    }
}
