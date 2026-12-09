// SPDX-License-Identifier: AGPL-3.0-only
//! `.denkocut/agents.json` is part of the project but not of the history,
//! holds no keys and no times, and writers take the history lock.
//!
//! A listed `agent:<slug>` is refused proposals and decisions outside its
//! area, and all of them while it's paused ([`check_proposal`],
//! [`check_decision`], called from `Project::propose` and `Project::decide`,
//! so every command goes through them). An agent that isn't listed works on
//! everything; people are never limited.
//!
//! `.denkocut/agents-seen.json` holds wall-clock times, so it isn't project
//! content: it's never copied, and deleting it only forgets who was connected.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::Args;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::commands::{Command, Ctx};
use crate::error::{conflict, invalid, not_found, Result};
use crate::model::{Author, AuthorKind, Edit, Operation, Side};
use crate::project::Project;
use crate::util::{now, write_json};

const AGENTS_FILE: &str = "agents.json";
const SEEN_FILE: &str = "agents-seen.json";
const MAX_NAME_CHARS: usize = 40;
const MAX_MODEL_CHARS: usize = 200;
const CONNECTED_SECONDS: i64 = 10 * 60;

/// What an agent works on.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum Area {
    #[default]
    Everything,
    Cuts,
    Captions,
    Broll,
    Audio,
    Color,
}

impl Area {
    /// "Claude works on {label} only."
    pub fn label(self) -> &'static str {
        match self {
            Area::Everything => "everything",
            Area::Cuts => "cuts and takes",
            Area::Captions => "captions",
            Area::Broll => "B-roll",
            Area::Audio => "audio",
            Area::Color => "color",
        }
    }

    fn refusal(self) -> &'static str {
        match self {
            Area::Everything => {
                "This change needs an agent that works on everything. Ask one, or change its area."
            }
            Area::Cuts => "This change is a cut. Ask a cuts agent, or change its area.",
            Area::Captions => {
                "This change is a captions change. Ask a captions agent, or change its area."
            }
            Area::Broll => {
                "This change is a B-roll change. Ask a B-roll agent, or change its area."
            }
            Area::Audio => "This change is a sound change. Ask an audio agent, or change its area.",
            Area::Color => "This change is a color change. Ask a color agent, or change its area.",
        }
    }
}

impl Area {
    pub fn tastes(self) -> &'static [&'static str] {
        match self {
            Area::Everything => &[
                "editing-taste",
                "broll-taste",
                "color-taste",
                "caption-taste",
                "sound-taste",
            ],
            Area::Cuts => &["editing-taste"],
            Area::Audio => &["editing-taste", "sound-taste"],
            Area::Captions => &["editing-taste", "caption-taste"],
            Area::Broll => &["editing-taste", "broll-taste"],
            Area::Color => &["editing-taste", "color-taste"],
        }
    }
}

/// Must agree with how [`areas`] places each command's operations. Commands
/// not listed (reading, setting up, deciding about changes, markers) are for
/// any agent.
const COMMAND_AREAS: &[(&str, &[Area])] = {
    use Area::*;
    &[
        ("cut", &[Cuts]),
        ("restore", &[Cuts]),
        ("clean", &[Cuts]),
        ("clip", &[Cuts]),
        ("replace", &[Cuts]),
        ("insert", &[Cuts]),
        ("freeze", &[Cuts]),
        ("transition", &[Cuts]),
        ("zoom", &[Cuts]),
        ("captions", &[Captions]),
        ("caption-text", &[Captions]),
        ("caption-break", &[Captions]),
        ("emphasis", &[Captions]),
        ("word-text", &[Captions]),
        ("audio", &[Audio]),
        ("audio-cut", &[Audio]),
        ("gain", &[Audio]),
        ("voice", &[Audio]),
        ("grade", &[Color]),
        ("match", &[Color]),
        ("graphic", &[Broll]),
        ("graphics-style", &[Broll]),
        ("side", &[Cuts, Audio]),
        ("transform", &[Cuts, Broll]),
        ("layout", &[Cuts, Broll]),
        ("place", &[Cuts, Broll, Audio]),
        ("unplace", &[Cuts, Broll, Audio]),
        ("trim", &[Cuts, Broll, Audio]),
        ("split", &[Cuts, Broll, Audio]),
        ("slip", &[Cuts, Broll, Audio]),
        ("speed", &[Cuts, Broll, Audio]),
        ("delete", &[Cuts, Broll, Audio]),
        ("close-gaps", &[Cuts, Broll, Audio]),
    ]
};

/// A command whose every change the engine would refuse isn't offered: it
/// only costs the agent tokens and turns.
pub fn offers(area: Area, command: &str) -> bool {
    area == Area::Everything
        || COMMAND_AREAS
            .iter()
            .find(|(name, _)| *name == command)
            .is_none_or(|(_, areas)| areas.contains(&area))
}

/// Where an agent runs: Claude Code or Codex run by the app ("chat")
/// or in the person's terminal, a model reached with a key or address, or
/// Claude through DenkoCut AI (the person's DenkoCut account, no key).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum Runtime {
    ClaudeChat,
    ClaudeTerminal,
    CodexChat,
    CodexTerminal,
    Anthropic,
    Openrouter,
    Local,
    Compatible,
    Denkocut,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    /// Made from the first name and kept when the agent is renamed, so its
    /// history and a running terminal keep working.
    pub slug: String,
    pub runtime: Runtime,
    pub area: Area,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AgentsFile {
    #[serde(default)]
    agents: Vec<Agent>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Seen {
    last_seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SeenFile {
    #[serde(default)]
    agents: BTreeMap<String, Seen>,
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn valid_name(name: &str) -> Result<String> {
    let name = name.trim();
    let count = name.chars().count();
    if count == 0 || count > MAX_NAME_CHARS {
        return Err(invalid(format!(
            "an agent's name is 1 to {MAX_NAME_CHARS} characters"
        )));
    }
    let allowed = |c: char| c.is_alphanumeric() || " -_,.".contains(c);
    if let Some(c) = name.chars().find(|&c| !allowed(c)) {
        return Err(invalid(format!(
            "an agent's name can have letters, digits, spaces, '-', '_', ',' and '.', not '{c}'"
        )));
    }
    if !name.chars().any(char::is_alphanumeric) {
        return Err(invalid("an agent's name needs a letter or a digit"));
    }
    Ok(name.to_string())
}

fn agents_path(dir: &Path) -> PathBuf {
    dir.join(AGENTS_FILE)
}

fn load(dir: &Path) -> Result<Vec<Agent>> {
    let path = agents_path(dir);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let file: AgentsFile = serde_json::from_slice(&std::fs::read(&path)?).map_err(|e| {
        conflict(format!(
            "{} can't be read ({e}), so no agent can make changes until it's fixed. Fix it, or move it away to start the list again.",
            path.display()
        ))
    })?;
    Ok(file.agents)
}

/// For changes besides proposals and decisions (making, switching or
/// renaming versions).
pub fn check_active(p: &Project, author: &Author) -> Result<()> {
    match listed(&p.dir, author)? {
        Some(agent) if agent.paused => Err(paused(&agent)),
        _ => Ok(()),
    }
}

fn listed(dir: &Path, author: &Author) -> Result<Option<Agent>> {
    if author.kind != AuthorKind::Agent {
        return Ok(None);
    }
    let slug = slug(&author.name);
    Ok(load(dir)?.into_iter().find(|a| a.slug == slug))
}

/// None for a change any agent may make (a marker).
pub fn areas(op: &Operation, track_of: &dyn Fn(&str) -> Option<String>) -> Vec<Area> {
    let track = |id: &str| match id.chars().next() {
        Some('a') => Area::Audio,
        Some('c') => Area::Captions,
        _ if id == "v1" => Area::Cuts,
        _ => Area::Broll,
    };
    // Something placed that can't be found needs an agent for everything.
    let item = |id: &str| track_of(id).map_or(Area::Everything, |t| track(&t));
    let mut out: Vec<Area> = match op {
        Operation::RemoveRanges { .. }
        | Operation::RestoreRanges { .. }
        | Operation::SetClipEnabled { .. }
        | Operation::SetClipBounds { .. }
        | Operation::SetClipOrder { .. }
        | Operation::PlaceInSequence { .. }
        | Operation::Split { .. }
        | Operation::Join { .. }
        | Operation::SetSpeed { .. }
        | Operation::AddTransition { .. }
        | Operation::RemoveTransition { .. }
        | Operation::RemoveWithGap { .. }
        | Operation::CloseGap { .. }
        | Operation::Insert { .. }
        | Operation::ReplaceRange { .. }
        | Operation::RemoveInsert { .. }
        | Operation::InsertFreeze { .. } => vec![Area::Cuts],
        Operation::SetSide { side, .. } => match side {
            Side::Picture => vec![Area::Cuts],
            Side::Sound => vec![Area::Audio],
        },
        Operation::SetCaptions { .. }
        | Operation::SetCaptionText { .. }
        | Operation::SetEmphasis { .. }
        | Operation::SetCaptionBreak { .. }
        | Operation::SetWordText { .. } => vec![Area::Captions],
        Operation::SetAudioJoin { .. }
        | Operation::SetAudio { .. }
        | Operation::SetGain { .. }
        | Operation::SetVoice { .. }
        | Operation::SetClipSound { .. }
        | Operation::SetRoomTone { .. } => vec![Area::Audio],
        Operation::SetGrade { .. } => vec![Area::Color],
        Operation::PlaceGraphic { .. } | Operation::SetGraphicsStyle { .. } => vec![Area::Broll],
        Operation::Place { track: t, .. } => vec![track(t)],
        Operation::MovePlaced { id, track: t, .. } => vec![item(id), track(t)],
        Operation::Unplace { id } | Operation::SplitPlaced { id, .. } => vec![item(id)],
        Operation::SetPlaced {
            id,
            at,
            src_in,
            length,
            speed,
            gain_db,
        } => {
            let mut v = Vec::new();
            if at.is_some() || src_in.is_some() || length.is_some() || speed.is_some() {
                v.push(item(id));
            }
            if gain_db.is_some() {
                v.push(Area::Audio);
            }
            v
        }
        Operation::SetTransform { item: i, .. } | Operation::SetPlayback { item: i, .. } => {
            vec![i.as_deref().map_or(Area::Cuts, item)]
        }
        Operation::AddTrack { id } | Operation::RemoveTrack { id } => vec![track(id)],
        Operation::SetTrack {
            id,
            hidden,
            muted,
            locked,
        } => {
            let mut v = Vec::new();
            if hidden.is_some() {
                v.push(track(id));
            }
            if muted.is_some() {
                v.push(Area::Audio);
            }
            // A lock is the person's guard: only an agent for everything
            // may set or lift one.
            if locked.is_some() {
                v.push(Area::Everything);
            }
            v
        }
        Operation::Steps { steps, .. } => steps.iter().flat_map(|s| areas(s, track_of)).collect(),
        Operation::AddMarker { .. } | Operation::RemoveMarker { .. } => Vec::new(),
    };
    let mut unique = Vec::new();
    for a in out.drain(..) {
        if !unique.contains(&a) {
            unique.push(a);
        }
    }
    unique
}

pub fn area_of(op: &Operation, track_of: &dyn Fn(&str) -> Option<String>) -> Option<Area> {
    match areas(op, track_of).as_slice() {
        [] => None,
        [one] => Some(*one),
        _ => Some(Area::Everything),
    }
}

fn outside(agent: &Agent, op: &Operation, edit: &Edit) -> Option<Area> {
    if agent.area == Area::Everything {
        return None;
    }
    let track_of = |id: &str| {
        edit.placed
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.track.clone())
    };
    areas(op, &track_of).into_iter().find(|&a| a != agent.area)
}

fn paused(agent: &Agent) -> crate::Error {
    conflict(format!(
        "{} is paused. Resume it to let it propose changes.",
        agent.name
    ))
}

/// Call with the history lock held.
pub(crate) fn check_proposal(p: &Project, author: &Author, op: &Operation) -> Result<()> {
    let Some(agent) = listed(&p.dir, author)? else {
        return Ok(());
    };
    if agent.paused {
        return Err(paused(&agent));
    }
    if agent.area == Area::Everything {
        return Ok(());
    }
    match outside(&agent, op, &p.edit()?) {
        None => Ok(()),
        Some(area) => Err(conflict(format!(
            "{} works on {} only. {}",
            agent.name,
            agent.area.label(),
            area.refusal()
        ))),
    }
}

pub fn check_decision(
    p: &Project,
    author: &Author,
    verb: &str,
    id: &str,
    op: &Operation,
    edit: &Edit,
) -> Result<()> {
    let Some(agent) = listed(&p.dir, author)? else {
        return Ok(());
    };
    if agent.paused {
        return Err(paused(&agent));
    }
    match outside(&agent, op, edit) {
        None => Ok(()),
        Some(area) => Err(conflict(format!(
            "{} works on {} only, so it can't {verb} {id}. {}",
            agent.name,
            agent.area.label(),
            area.refusal()
        ))),
    }
}

/// Never creates a project or the agents list.
pub fn record_seen(project: &Path, author: &Author, client: Option<&str>) -> Result<bool> {
    let dir = Project::locate_dir(project);
    if author.kind != AuthorKind::Agent || !agents_path(&dir).is_file() {
        return Ok(false);
    }
    // Only a listed agent takes the lock (to write the file whole and not
    // lose another agent's line), so other calls never wait for it.
    let Some(agent) = listed(&dir, author)? else {
        return Ok(false);
    };
    let p = Project::open(project)?;
    let _lock = p.write_lock()?;
    let path = p.dir.join(SEEN_FILE);
    let mut seen: SeenFile = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => SeenFile::default(),
    };
    let entry = seen.agents.entry(agent.slug).or_default();
    entry.last_seen = now();
    if let Some(client) = client {
        entry.client = Some(client.to_string());
    }
    write_json(&path, &seen)?;
    Ok(true)
}

fn list_json(p: &Project) -> Result<Value> {
    let seen: SeenFile = std::fs::read(p.dir.join(SEEN_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let now = chrono::Utc::now();
    let agents: Vec<Value> = load(&p.dir)?
        .into_iter()
        .map(|a| {
            let seen = seen.agents.get(&a.slug);
            let last_seen = seen.map(|s| s.last_seen.clone());
            let connected = last_seen
                .as_deref()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .is_some_and(|t| {
                    // A time ahead of this clock (another computer's) only
                    // counts within a minute.
                    let age = (now - t.to_utc()).num_seconds();
                    (-60..=CONNECTED_SECONDS).contains(&age)
                });
            json!({
                "name": a.name,
                "slug": a.slug,
                "author": format!("agent:{}", a.slug),
                "runtime": a.runtime,
                "area": a.area,
                "model": a.model,
                "paused": a.paused,
                "last_seen": last_seen,
                "client": seen.and_then(|s| s.client.clone()),
                "connected": connected,
            })
        })
        .collect();
    Ok(json!({ "agents": agents }))
}

/// What `agent` does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum AgentAction {
    #[default]
    List,
    Add,
    Remove,
    Pause,
    Resume,
    Set,
}

/// The agents on this video, each working in its own area (several can work at once, and every change lands in one list of proposals): "list" (the default) shows them; "add" adds --name with --runtime, --area (everything if left out) and --model; "remove", "pause" and "resume" act on --name; "set" changes its --runtime, --area or --model (an empty --model clears it) or renames it to --new-name. An agent proposes as `agent:<slug>` (`result.agents[].author`), and the engine refuses its changes outside its area, and all of them while it's paused (code `conflict`). Only a person, or an agent that works on everything, can change the list.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct AgentCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "list" (the default), "add", "remove", "pause", "resume" or "set".
    #[arg(long, value_enum, default_value = "list")]
    #[serde(default)]
    pub action: AgentAction,
    /// The agent's name (1 to 40 letters, digits, spaces, '-', '_', ',' or '.'), e.g. "Claude, B-roll". Unique, not case-sensitive.
    #[arg(long)]
    #[serde(default)]
    pub name: Option<String>,
    /// Where it runs: claude-chat, claude-terminal, codex-chat, codex-terminal, anthropic, openrouter, local, compatible or denkocut (Claude through DenkoCut AI). Needed for add.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub runtime: Option<Runtime>,
    /// What it works on: everything, cuts, captions, broll, audio or color.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub area: Option<Area>,
    /// The model it uses, as the service names it (no keys). Empty clears it.
    #[arg(long)]
    #[serde(default)]
    pub model: Option<String>,
    /// For set: its new name (its author id stays the same).
    #[arg(long)]
    #[serde(default)]
    pub new_name: Option<String>,
}

impl Command for AgentCmd {
    const NAME: &'static str = "agent";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        if self.action != AgentAction::List {
            let _lock = p.write_lock()?;
            if let Some(me) = listed(&p.dir, &ctx.author)? {
                if me.paused || me.area != Area::Everything {
                    return Err(conflict(format!(
                        "{} can't change the agents. Only a person, or an agent that works on everything, can.",
                        me.name
                    )));
                }
            }
            let mut agents = load(&p.dir)?;
            let before: Vec<String> = agents.iter().map(|a| a.slug.clone()).collect();
            self.change(&mut agents)?;
            write_json(
                &agents_path(&p.dir),
                &AgentsFile {
                    agents: agents.clone(),
                },
            )?;
            // A removed agent's conversations go with it, after the list no
            // longer has it: if deleting them fails, the agent is still gone.
            for slug in before
                .iter()
                .filter(|s| !agents.iter().any(|a| &&a.slug == s))
            {
                crate::conversations::delete_all(&p, slug)?;
            }
        }
        list_json(&p)
    }
}

impl AgentCmd {
    fn change(&self, agents: &mut Vec<Agent>) -> Result<()> {
        let name = valid_name(
            self.name
                .as_deref()
                .ok_or_else(|| invalid("give the agent's --name"))?,
        )?;
        let model = match self.model.as_deref().map(str::trim) {
            Some(m) if m.chars().count() > MAX_MODEL_CHARS => {
                return Err(invalid(format!(
                    "a model name is at most {MAX_MODEL_CHARS} characters"
                )))
            }
            Some("") => Some(None),
            Some(m) => Some(Some(m.to_string())),
            None => None,
        };
        let taken = |agents: &[Agent], name: &str, except: Option<usize>| {
            agents
                .iter()
                .enumerate()
                .any(|(i, a)| Some(i) != except && a.name.to_lowercase() == name.to_lowercase())
        };
        if self.action == AgentAction::Add {
            let slug = slug(&name);
            if taken(agents, &name, None) {
                return Err(conflict(format!(
                    "there's already an agent called {name}. Choose another name."
                )));
            }
            if let Some(other) = agents.iter().find(|a| a.slug == slug) {
                return Err(conflict(format!(
                    "{name} would record its changes as agent:{slug}, like {}. Choose another name.",
                    other.name
                )));
            }
            let runtime = self.runtime.ok_or_else(|| {
                invalid("give --runtime: claude-chat, claude-terminal, codex-chat, codex-terminal, anthropic, openrouter, local, compatible or denkocut")
            })?;
            agents.push(Agent {
                name,
                slug,
                runtime,
                area: self.area.unwrap_or_default(),
                model: model.flatten(),
                paused: false,
            });
            return Ok(());
        }
        let index = agents
            .iter()
            .position(|a| a.name.to_lowercase() == name.to_lowercase())
            .ok_or_else(|| {
                let names: Vec<&str> = agents.iter().map(|a| a.name.as_str()).collect();
                let list = if names.is_empty() {
                    "There are none yet.".to_string()
                } else {
                    format!("Agents: {}.", names.join("; "))
                };
                not_found(format!("there's no agent called {name}. {list}"))
            })?;
        match self.action {
            AgentAction::List | AgentAction::Add => {}
            AgentAction::Remove => {
                agents.remove(index);
            }
            AgentAction::Pause => agents[index].paused = true,
            AgentAction::Resume => agents[index].paused = false,
            AgentAction::Set => {
                let new_name = self.new_name.as_deref().map(valid_name).transpose()?;
                if self.runtime.is_none()
                    && self.area.is_none()
                    && model.is_none()
                    && new_name.is_none()
                {
                    return Err(invalid(
                        "give what to change: --runtime, --area, --model or --new-name",
                    ));
                }
                if let Some(new_name) = new_name {
                    if taken(agents, &new_name, Some(index)) {
                        return Err(conflict(format!(
                            "there's already an agent called {new_name}. Choose another name."
                        )));
                    }
                    agents[index].name = new_name;
                }
                let agent = &mut agents[index];
                if let Some(runtime) = self.runtime {
                    agent.runtime = runtime;
                }
                if let Some(area) = self.area {
                    agent.area = area;
                }
                if let Some(model) = model {
                    agent.model = model;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::commands::run_json;
    use crate::error::Code;
    use crate::model::{
        default_targets, MediaItem, MediaKind, ProposalStatus, SourcePoint, TimeRange,
    };
    use crate::project::{Decision, ProjectFile};

    #[test]
    fn a_specialist_is_offered_every_command_but_those_the_engine_would_refuse_it() {
        let names: Vec<&str> = crate::commands::list().iter().map(|c| c.name).collect();
        // Every command the table names exists, so a rename can't leave a stale line behind.
        for (name, _) in COMMAND_AREAS {
            assert!(names.contains(name), "{name} isn't a command");
        }
        assert!(names.iter().all(|n| offers(Area::Everything, n)));
        for kept in [
            "status",
            "transcript",
            "timeline",
            "activity",
            "notes",
            "skill",
            "shots",
            "marker",
            "apply",
            "undo",
            "track",
            "render",
            "captions",
            "emphasis",
            "word-text",
        ] {
            assert!(offers(Area::Captions, kept), "{kept}");
        }
        for dropped in [
            "cut",
            "grade",
            "match",
            "graphic",
            "graphics-style",
            "gain",
            "place",
            "transform",
            "side",
        ] {
            assert!(!offers(Area::Captions, dropped), "{dropped}");
        }
        assert!(
            offers(Area::Broll, "place")
                && offers(Area::Audio, "place")
                && offers(Area::Cuts, "place")
        );
        assert!(offers(Area::Audio, "side") && !offers(Area::Broll, "side"));
        assert!(offers(Area::Color, "grade") && !offers(Area::Color, "place"));
    }

    #[test]
    fn each_area_starts_with_the_editing_taste_and_its_own() {
        assert_eq!(Area::Everything.tastes().len(), 5);
        for area in [
            Area::Cuts,
            Area::Captions,
            Area::Broll,
            Area::Audio,
            Area::Color,
        ] {
            assert_eq!(area.tastes()[0], "editing-taste");
        }
        assert_eq!(Area::Captions.tastes(), ["editing-taste", "caption-taste"]);
        assert_eq!(Area::Broll.tastes(), ["editing-taste", "broll-taste"]);
        assert_eq!(Area::Color.tastes(), ["editing-taste", "color-taste"]);
        assert_eq!(Area::Audio.tastes(), ["editing-taste", "sound-taste"]);
    }

    /// A saved project with one (fake) clip, m1, and no history.
    fn project(name: &str) -> Project {
        let root =
            std::env::temp_dir().join(format!("denkocut-agents-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.mp4"), b"not really a video").unwrap();
        let p = Project {
            dir: root.join(".denkocut"),
            root,
            file: ProjectFile {
                format_version: 2,
                name: name.into(),
                engine_version: crate::ENGINE_VERSION.into(),
                created: String::new(),
                media: vec![MediaItem {
                    id: "m1".into(),
                    path: "a.mp4".into(),
                    fingerprint: String::new(),
                    kind: MediaKind::Video,
                    starts_left_out: false,
                    info: crate::probe::MediaInfo::default(),
                }],
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        p.save().unwrap();
        p
    }

    fn ctx(author: &str) -> Ctx {
        Ctx::new(Author::parse(author), Arc::new(|_: &str| {}))
    }

    fn agent_as(p: &Project, author: &str, mut args: Value) -> Result<Value> {
        args["project"] = json!(p.root);
        run_json("agent", args, &ctx(author))
    }

    fn agent(p: &Project, args: Value) -> Value {
        agent_as(p, "human", args).unwrap()
    }

    fn add(p: &Project, name: &str, area: &str) {
        agent(
            p,
            json!({ "action": "add", "name": name, "runtime": "claude-terminal", "area": area }),
        );
    }

    fn cut() -> Operation {
        Operation::RemoveRanges {
            ranges: vec![TimeRange {
                media_id: "m1".into(),
                start: 1.0,
                end: 2.0,
            }],
            label: "manual".into(),
        }
    }

    fn captions() -> Operation {
        Operation::SetCaptions {
            enabled: Some(false),
            style: None,
            max_words: None,
            position: None,
            lines: None,
            case: None,
            size: None,
            highlight_word: None,
            highlight_color: None,
            follow_transcript: None,
            horizontal: None,
            place_horizontal: None,
            place_vertical: None,
            box_color: None,
            box_text_color: None,
            emphasis_color: None,
            font: None,
        }
    }

    fn broll() -> Operation {
        Operation::SetGraphicsStyle {
            style: "punchy".into(),
            look: None,
        }
    }

    fn audio() -> Operation {
        Operation::SetAudio {
            crossfade_frames: 3,
        }
    }

    fn color() -> Operation {
        Operation::SetGrade {
            range: None,
            media: Some("m1".into()),
            item: None,
            grade: Box::default(),
            reset: true,
        }
    }

    fn marker() -> Operation {
        Operation::AddMarker {
            at: SourcePoint {
                media_id: "m1".into(),
                time: 1.0,
            },
            label: "look".into(),
        }
    }

    fn propose(p: &mut Project, author: &str, op: Operation) -> Result<String> {
        p.propose(&Author::parse(author), "test", op)
    }

    #[test]
    fn agents_are_added_listed_changed_renamed_paused_and_removed() {
        let p = project("crud");
        assert_eq!(agent(&p, json!({})), json!({ "agents": [] }));
        add(&p, "Claude, B-roll", "broll");
        agent(
            &p,
            json!({ "action": "add", "name": "Codex", "runtime": "codex-chat", "model": "gpt-x" }),
        );
        let list = agent(&p, json!({ "action": "list" }));
        let first = &list["agents"][0];
        assert_eq!(first["name"], "Claude, B-roll");
        assert_eq!(first["slug"], "claude-b-roll");
        assert_eq!(first["author"], "agent:claude-b-roll");
        assert_eq!(first["runtime"], "claude-terminal");
        assert_eq!(first["area"], "broll");
        assert_eq!(first["model"], Value::Null);
        assert_eq!(first["paused"], false);
        assert_eq!(first["connected"], false);
        assert_eq!(first["last_seen"], Value::Null);
        assert_eq!(list["agents"][1]["area"], "everything");
        assert_eq!(list["agents"][1]["model"], "gpt-x");

        let set = agent(
            &p,
            json!({ "action": "set", "name": "claude, b-roll", "area": "audio", "new_name": "Claude, sound", "model": "claude-opus-5-5" }),
        );
        let first = &set["agents"][0];
        assert_eq!(first["name"], "Claude, sound");
        assert_eq!(first["slug"], "claude-b-roll", "the author id stays");
        assert_eq!(first["area"], "audio");
        assert_eq!(first["model"], "claude-opus-5-5");
        let cleared = agent(
            &p,
            json!({ "action": "set", "name": "Claude, sound", "model": "" }),
        );
        assert_eq!(cleared["agents"][0]["model"], Value::Null);

        let paused = agent(&p, json!({ "action": "pause", "name": "Codex" }));
        assert_eq!(paused["agents"][1]["paused"], true);
        let resumed = agent(&p, json!({ "action": "resume", "name": "codex" }));
        assert_eq!(resumed["agents"][1]["paused"], false);
        let codex = with_conversation(&p, "codex");
        let kept = with_conversation(&p, "claude-b-roll");
        let removed = agent(&p, json!({ "action": "remove", "name": "Codex" }));
        assert_eq!(removed["agents"].as_array().unwrap().len(), 1);
        assert!(!codex.exists());
        assert!(kept.join("c1.jsonl").exists());

        let stored: Value =
            serde_json::from_slice(&std::fs::read(p.dir.join("agents.json")).unwrap()).unwrap();
        assert_eq!(
            stored,
            json!({ "agents": [{ "name": "Claude, sound", "slug": "claude-b-roll", "runtime": "claude-terminal", "area": "audio", "paused": false }] })
        );
        let _ = std::fs::remove_dir_all(&p.root);
    }

    fn with_conversation(p: &Project, slug: &str) -> std::path::PathBuf {
        let dir = p.dir.join("conversations").join(slug);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("c1.jsonl"),
            "{}
",
        )
        .unwrap();
        dir
    }

    #[test]
    fn bad_names_duplicates_and_unknown_agents_carry_their_codes() {
        let p = project("names");
        add(&p, "Claude", "everything");
        let code = |args: Value| agent_as(&p, "human", args).unwrap_err().code();
        let add_named = |name: &str| json!({ "action": "add", "name": name, "runtime": "local" });
        assert_eq!(code(add_named("")), Code::InvalidInput);
        assert_eq!(code(add_named(&"x".repeat(41))), Code::InvalidInput);
        assert_eq!(code(add_named("Claude: cuts")), Code::InvalidInput);
        assert_eq!(code(add_named("--")), Code::InvalidInput);
        assert_eq!(code(add_named("CLAUDE")), Code::Conflict);
        assert_eq!(
            code(json!({ "action": "add", "name": "No runtime" })),
            Code::InvalidInput
        );
        assert_eq!(
            code(json!({ "action": "pause", "name": "Gone" })),
            Code::NotFound
        );
        assert_eq!(
            code(json!({ "action": "set", "name": "Claude" })),
            Code::InvalidInput
        );
        assert_eq!(slug("  Claude,  B-roll 2 "), "claude-b-roll-2");
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn each_area_takes_its_own_changes_and_refuses_the_rest() {
        let mut p = project("areas");
        let changes = [
            ("cuts", cut(), "This change is a cut. Ask a cuts agent"),
            (
                "captions",
                captions(),
                "This change is a captions change. Ask a captions agent",
            ),
            (
                "broll",
                broll(),
                "This change is a B-roll change. Ask a B-roll agent",
            ),
            (
                "audio",
                audio(),
                "This change is a sound change. Ask an audio agent",
            ),
            (
                "color",
                color(),
                "This change is a color change. Ask a color agent",
            ),
        ];
        for (area, ..) in &changes {
            add(&p, &format!("Claude {area}"), area);
        }
        for (area, _, _) in &changes {
            let author = format!("agent:claude-{area}");
            let label = match *area {
                "cuts" => "cuts and takes",
                "broll" => "B-roll",
                a => a,
            };
            for (other, op, sentence) in &changes {
                let result = propose(&mut p, &author, op.clone());
                if area == other {
                    assert!(result.is_ok(), "{area} refused its own change");
                    continue;
                }
                let e = result.unwrap_err();
                assert_eq!(e.code(), Code::Conflict);
                assert_eq!(
                    e.to_string(),
                    format!("Claude {area} works on {label} only. {sentence}, or change its area.")
                );
            }
            assert!(propose(&mut p, &author, marker()).is_ok());
        }
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn people_unlisted_agents_and_agents_for_everything_are_not_limited() {
        let mut p = project("open");
        add(&p, "Claude, B-roll", "broll");
        add(&p, "Lead", "everything");
        for author in ["human", "agent:claude-code", "agent:cli", "agent:lead"] {
            for op in [cut(), captions(), broll(), audio(), color()] {
                assert!(propose(&mut p, author, op).is_ok(), "{author}");
            }
        }
        // The name as typed works as the author too.
        assert!(propose(&mut p, "agent:Claude, B-roll", broll()).is_ok());
        assert!(propose(&mut p, "agent:Claude, B-roll", cut()).is_err());
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn a_paused_agent_can_propose_and_decide_nothing() {
        let mut p = project("paused");
        add(&p, "Cutter", "cuts");
        let id = propose(&mut p, "human", cut()).unwrap();
        agent(&p, json!({ "action": "pause", "name": "Cutter" }));
        let e = propose(&mut p, "agent:cutter", cut()).unwrap_err();
        assert_eq!(e.code(), Code::Conflict);
        assert_eq!(
            e.to_string(),
            "Cutter is paused. Resume it to let it propose changes."
        );
        let e = p
            .decide(&id, Decision::Apply, &Author::parse("agent:cutter"))
            .unwrap_err();
        assert_eq!(e.code(), Code::Conflict);
        agent(&p, json!({ "action": "resume", "name": "Cutter" }));
        assert!(propose(&mut p, "agent:cutter", cut()).is_ok());
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn agents_apply_reject_and_undo_only_in_their_area() {
        let mut p = project("decide");
        add(&p, "Cutter", "cuts");
        add(&p, "Captioner", "captions");
        let human = Author::human();
        let cutter = Author::parse("agent:cutter");
        let captioner = Author::parse("agent:captioner");
        let a_cut = propose(&mut p, "human", cut()).unwrap();
        let e = p.decide(&a_cut, Decision::Apply, &captioner).unwrap_err();
        assert_eq!(e.code(), Code::Conflict);
        assert_eq!(
            e.to_string(),
            format!("Captioner works on captions only, so it can't apply {a_cut}. This change is a cut. Ask a cuts agent, or change its area.")
        );
        p.decide(&a_cut, Decision::Apply, &cutter).unwrap();
        assert!(p.decide(&a_cut, Decision::Undo, &captioner).is_err());
        p.decide(&a_cut, Decision::Undo, &cutter).unwrap();
        p.decide(&a_cut, Decision::Apply, &human).unwrap();

        let caption_change = propose(&mut p, "human", captions()).unwrap();
        let other_cut = propose(&mut p, "human", cut()).unwrap();
        let decided = run_json(
            "apply",
            json!({ "project": p.root, "all": true }),
            &ctx("agent:captioner"),
        )
        .unwrap();
        assert_eq!(decided["decided"], json!([caption_change]));
        assert_eq!(
            p.proposal(&other_cut).unwrap().status,
            ProposalStatus::Proposed
        );
        let e = run_json(
            "reject",
            json!({ "project": p.root, "all": true }),
            &ctx("agent:captioner"),
        )
        .unwrap_err();
        assert_eq!(e.code(), Code::Conflict, "{e}");
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn only_people_and_agents_for_everything_change_the_agents() {
        let p = project("guard");
        add(&p, "Cutter", "cuts");
        add(&p, "Lead", "everything");
        let e = agent_as(
            &p,
            "agent:cutter",
            json!({ "action": "set", "name": "Cutter", "area": "everything" }),
        )
        .unwrap_err();
        assert_eq!(e.code(), Code::Conflict);
        assert!(
            agent_as(&p, "agent:cutter", json!({})).is_ok(),
            "listing is open"
        );
        assert!(agent_as(
            &p,
            "agent:lead",
            json!({ "action": "set", "name": "Cutter", "area": "audio" })
        )
        .is_ok());
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn a_broken_agents_list_stops_agents_but_never_people() {
        let mut p = project("broken");
        std::fs::write(p.dir.join("agents.json"), b"{ not json").unwrap();
        let e = propose(&mut p, "agent:claude-code", cut()).unwrap_err();
        assert_eq!(e.code(), Code::Conflict);
        assert!(e.to_string().contains("move it away"), "{e}");
        assert!(propose(&mut p, "human", cut()).is_ok());
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn a_paused_agent_changes_no_version_and_apply_all_says_what_it_left() {
        let mut p = project("versions");
        add(&p, "Cutter", "cuts");
        let a_cut = propose(&mut p, "human", cut()).unwrap();
        let captions_change = propose(&mut p, "human", captions()).unwrap();
        let applied = run_json(
            "apply",
            json!({ "project": p.root, "all": true }),
            &ctx("agent:cutter"),
        )
        .unwrap();
        assert_eq!(applied["decided"], json!([a_cut]));
        assert_eq!(applied["skipped"], json!([captions_change]));

        agent(&p, json!({ "action": "pause", "name": "Cutter" }));
        let e = run_json(
            "version",
            json!({ "project": p.root, "action": "new", "name": "Try" }),
            &ctx("agent:cutter"),
        )
        .unwrap_err();
        assert_eq!(e.code(), Code::Conflict);
        assert!(run_json(
            "version",
            json!({ "project": p.root }),
            &ctx("agent:cutter")
        )
        .is_ok());
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn ambiguous_changes_belong_to_the_area_that_owns_their_result() {
        let none = |_: &str| None;
        let audio_track = |_: &str| Some("a2".to_string());
        let video_track = |_: &str| Some("v2".to_string());
        let at = SourcePoint {
            media_id: "m1".into(),
            time: 1.0,
        };
        let j_cut = Operation::SetAudioJoin {
            from: at.clone(),
            to: at.clone(),
            kind: "j".into(),
            seconds: 0.5,
        };
        assert_eq!(areas(&j_cut, &none), [Area::Audio]);
        let dissolve = Operation::AddTransition {
            at: at.clone(),
            kind: "dissolve".into(),
            duration: 0.5,
        };
        assert_eq!(areas(&dissolve, &none), [Area::Cuts]);
        assert!(areas(&marker(), &none).is_empty());
        let lock = Operation::SetTrack {
            id: "v2".into(),
            hidden: None,
            muted: None,
            locked: Some(true),
        };
        assert_eq!(areas(&lock, &none), [Area::Everything]);
        let unplace = Operation::Unplace { id: "p3".into() };
        assert_eq!(areas(&unplace, &audio_track), [Area::Audio]);
        assert_eq!(areas(&unplace, &video_track), [Area::Broll]);
        assert_eq!(areas(&unplace, &none), [Area::Everything]);
        let louder = Operation::SetPlaced {
            id: "p3".into(),
            at: None,
            src_in: None,
            length: None,
            speed: None,
            gain_db: Some(-6.0),
        };
        assert_eq!(areas(&louder, &video_track), [Area::Audio]);
        let both = Operation::Steps {
            label: "x".into(),
            steps: vec![cut(), captions()],
        };
        assert_eq!(areas(&both, &none), [Area::Cuts, Area::Captions]);
        assert_eq!(area_of(&both, &none), Some(Area::Everything));
    }
}
