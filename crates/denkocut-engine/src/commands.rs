//! Every engine command, defined once: a `denkocut <command>` subcommand, an
//! MCP tool and a desktop-app call with exactly the same inputs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::analyze::{self, CleanOptions};
use crate::check;
use crate::edit;
use crate::error::{conflict, invalid, not_found, Code, Result};
use crate::layout;
use crate::main_edits;
use crate::model::{
    Author, AuthorKind, Edit, MediaItem, MediaKind, Operation, ProposalStatus, Reanchor,
    SourcePoint, Splice, TimeRange, TimelineSegment, Track, TrackKind, Word,
};
use crate::piece_ops;
use crate::presets;
use crate::probe;
use crate::project::{Decision, Project};
use crate::render::{self, CaptionsMode, RenderOptions};
use crate::speech_settings;
use crate::timeline_ops::{
    as_one, carry_transition, check_finite, clamp_checked, cut_joins, grow_steps, keep_piece,
    moment_outside, piece_at, piece_room, placed_now, remove_step, sequence_slot, shift_after,
    target_track,
};
use crate::tools::Tools;
use crate::transcribe;
use crate::util::{clock, round3};
use crate::views::{self, status_json, transcript_lines};
use crate::waveform;

pub use crate::activity::ActivityCmd;
pub use crate::agents::AgentCmd;
pub use crate::conversations::ConversationCmd;

pub type Progress = Arc<dyn Fn(&str) + Send + Sync>;

pub struct Ctx {
    pub tools: Tools,
    pub author: Author,
    pub progress: Progress,
    pub auto_apply: Option<AutoApply>,
}

impl Ctx {
    pub fn new(author: Author, progress: Progress) -> Self {
        Self {
            tools: Tools::locate(),
            author,
            progress,
            auto_apply: None,
        }
    }

    fn applies(&self, asked: bool, op: &Operation) -> bool {
        asked || self.auto_apply.is_some_and(|a| a.covers(op))
    }

    pub(crate) fn say(&self, text: &str) {
        (self.progress)(text)
    }
}

/// Changes an agent applies as it makes them (`--auto-apply`), for a person
/// who'd rather undo than approve: the desktop app sets it from what its
/// agents may do. Without it, changes wait for review unless `--apply`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoApply {
    /// Only cuts of long pauses and filler words.
    Small,
    /// Every change.
    All,
}

impl AutoApply {
    pub fn covers(self, op: &Operation) -> bool {
        match self {
            AutoApply::All => true,
            AutoApply::Small => {
                matches!(op, Operation::RemoveRanges { label, .. } if label == "pause" || label == "filler")
            }
        }
    }
}

pub trait Command: DeserializeOwned + JsonSchema {
    const NAME: &'static str;
    fn run(self, ctx: &Ctx) -> Result<Value>;
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CommandInfo {
    pub name: &'static str,
    pub description: String,
    pub input_schema: Value,
}

/// Leave out of an input schema what tells an agent nothing, since every
/// agent reads every schema on every turn: a value left out already
/// means null, false or an empty list.
fn compact(schema: &mut Value) {
    match schema {
        Value::Object(obj) => {
            if let Some(Value::Array(branches)) = obj.get("anyOf") {
                let kept: Vec<Value> = branches
                    .iter()
                    .filter(|b| b.get("type") != Some(&json!("null")))
                    .cloned()
                    .collect();
                if let [only] = kept.as_slice() {
                    obj.remove("anyOf");
                    if let Value::Object(inner) = only {
                        for (k, v) in inner {
                            obj.entry(k.clone()).or_insert_with(|| v.clone());
                        }
                    }
                }
            }
            if let Some(Value::Array(types)) = obj.get("type") {
                let kept: Vec<Value> = types.iter().filter(|t| *t != "null").cloned().collect();
                if let [only] = kept.as_slice() {
                    obj.insert("type".into(), only.clone());
                }
            }
            if let Some(Value::Array(values)) = obj.get_mut("enum") {
                values.retain(|v| !v.is_null());
            }
            if let Some(Value::Array(branches)) = obj.get_mut("oneOf") {
                branches.retain(|b| b.get("type") != Some(&json!("null")));
            }
            if matches!(obj.get("default"), Some(d) if d.is_null() || d == &json!(false) || d == &json!([]))
            {
                obj.remove("default");
            }
            let format = obj.get("format").and_then(Value::as_str).unwrap_or("");
            if format == "double" || (format.starts_with("uint") && obj.contains_key("minimum")) {
                obj.remove("format");
            }
            for (key, value) in obj.iter_mut() {
                // A property map's keys are field names: compact each field, not the map.
                if key == "properties" {
                    if let Value::Object(fields) = value {
                        fields.values_mut().for_each(compact);
                    }
                } else {
                    compact(value);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(compact),
        _ => {}
    }
}

fn info<T: Command>() -> CommandInfo {
    let mut schema = serde_json::to_value(schemars::schema_for!(T))
        .unwrap_or_else(|_| json!({"type": "object"}));
    let description = schema
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(obj) = schema.as_object_mut() {
        obj.remove("$schema");
        obj.remove("title");
        obj.remove("description");
        obj.entry("properties").or_insert_with(|| json!({}));
    }
    compact(&mut schema);
    CommandInfo {
        name: T::NAME,
        description,
        input_schema: schema,
    }
}

macro_rules! registry {
    ($($t:ty),* $(,)?) => {
        pub fn list() -> Vec<CommandInfo> {
            vec![$(info::<$t>()),*]
        }

        pub fn run_json(name: &str, args: Value, ctx: &Ctx) -> Result<Value> {
            let args = if args.is_null() { json!({}) } else { args };
            $(
                if name == <$t as Command>::NAME {
                    let input: $t = serde_json::from_value(args)
                        .map_err(|e| invalid(format!("invalid input for '{name}': {e}")))?;
                    return input.run(ctx);
                }
            )*
            Err(invalid(format!("unknown command '{name}'")))
        }
    };
}

registry!(
    Doctor,
    Init,
    Add,
    CopyProject,
    Status,
    Probe,
    Transcribe,
    TranscriptView,
    Analyze,
    Clean,
    Cut,
    Restore,
    Clip,
    Captions,
    CaptionTextCmd,
    EmphasisCmd,
    CaptionBreakCmd,
    WordText,
    Proposals,
    Apply,
    Reject,
    Undo,
    Redo,
    Place,
    Unplace,
    TrackCmd,
    Split,
    Trim,
    Slip,
    Speed,
    TransformCmd,
    ZoomCmd,
    LayoutCmd,
    VoiceCmd,
    SoundCmd,
    SkillCmd,
    Gain,
    FreezeCmd,
    TransitionCmd,
    MarkerCmd,
    SideCmd,
    CloseGaps,
    AudioCut,
    AudioCmd,
    Delete,
    Replace,
    InsertCmd,
    VersionCmd,
    SyncCmd,
    AgentCmd,
    ActivityCmd,
    ConversationCmd,
    ProxyCmd,
    PosterCmd,
    MusicCmd,
    GradeCmd,
    LutCmd,
    ScopesCmd,
    ShotsCmd,
    CritiqueCmd,
    FacesCmd,
    FindCmd,
    MatchCmd,
    MomentsCmd,
    GraphicsStyleCmd,
    BrandKitCmd,
    EditingPreferencesCmd,
    NotesCmd,
    ReferenceCmd,
    TranscriptionCmd,
    GraphicCmd,
    GraphicRenderCmd,
    GraphicPreviewCmd,
    Render,
    PresetsCmd,
    Export,
    Check,
    TimelineView,
);

fn proposal_json(p: &Project, id: &str) -> Result<Value> {
    Ok(serde_json::to_value(p.proposal(id)?)?)
}

pub(crate) fn parse_word_id(text: &str) -> Result<(String, usize)> {
    let (media, word) = text.trim().split_once(".w").ok_or_else(|| {
        invalid(format!(
            "'{text}' is not a word id (expected something like m1.w12)"
        ))
    })?;
    let index: usize = word
        .parse()
        .map_err(|_| invalid(format!("'{text}' is not a word id")))?;
    Ok((media.to_string(), index))
}

/// Resolve "m1.w10..m1.w15" (or a single id) to a time range covering the
/// words, padded slightly without touching neighbouring words.
fn words_to_range(p: &Project, spec: &str) -> Result<(TimeRange, String)> {
    let (a, b) = match spec.split_once("..") {
        Some((a, b)) => (a, b),
        None => (spec, spec),
    };
    let (media_a, ia) = parse_word_id(a)?;
    let (media_b, ib) = parse_word_id(b)?;
    if media_a != media_b {
        return Err(invalid("a word range must stay inside one clip"));
    }
    let transcript = p
        .transcript(&media_a)?
        .ok_or_else(|| conflict(format!("clip {media_a} isn't transcribed yet")))?;
    let (lo, hi) = (ia.min(ib), ia.max(ib));
    let words: &[Word] = &transcript.words;
    if hi >= words.len() {
        return Err(not_found(format!(
            "clip {media_a} only has {} words",
            words.len()
        )));
    }
    let prev_end = if lo > 0 { words[lo - 1].end } else { 0.0 };
    let next_start = words
        .get(hi + 1)
        .map(|w| w.start)
        .unwrap_or(words[hi].end + 0.3);
    let start = (words[lo].start - 0.03).max(prev_end);
    let end = (words[hi].end + 0.03).min(next_start);
    let text = words[lo..=hi]
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Ok((
        TimeRange {
            media_id: media_a,
            start,
            end,
        },
        text,
    ))
}

fn target_range(
    p: &Project,
    words: &Option<String>,
    media: &Option<String>,
    from: Option<f64>,
    to: Option<f64>,
) -> Result<(TimeRange, String)> {
    if let Some(spec) = words {
        return words_to_range(p, spec);
    }
    match (media, from, to) {
        (Some(m), Some(a), Some(b)) if b > a => {
            p.media(m)?;
            Ok((
                TimeRange {
                    media_id: m.clone(),
                    start: a,
                    end: b,
                },
                format!("{m} {a:.2}–{b:.2} s"),
            ))
        }
        _ => Err(invalid(
            "give either --words m1.w10..m1.w15, or --media m1 --from <seconds> --to <seconds>",
        )),
    }
}

fn propose_maybe_apply(
    ctx: &Ctx,
    p: &mut Project,
    reason: &str,
    op: Operation,
    apply: bool,
) -> Result<Value> {
    let before = p.edit()?;
    edit::check_unlocked(&before, &op)?;
    let apply = ctx.applies(apply, &op);
    // A change to the main video: what it leaves on screen to look at.
    let main = op.tracks_touched(&before).iter().any(|t| t == "v1");
    let preview = (main && !apply).then(|| crate::piece_ops::preview(&before, &op));
    let id = p.propose(&ctx.author, reason, op)?;
    if apply {
        p.decide(&id, Decision::Apply, &ctx.author)?;
    }
    let edit = p.edit()?;
    let mut out = json!({
        "proposal": proposal_json(p, &id)?,
        "planned_duration": render::snapped_duration(p, &edit),
    });
    if main {
        let after = preview.as_ref().unwrap_or(&edit);
        let notes = crate::cut_notes::new_notes(
            &ctx.tools,
            p,
            &render::segments(p, &before),
            &render::segments(p, after),
        );
        if !notes.is_empty() {
            out["notes"] = json!(notes);
        }
    }
    Ok(out)
}

/// What `track` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum TrackAction {
    Add,
    Remove,
    Set,
}

/// The kind of a new track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum NewTrackKind {
    Video,
    Audio,
}

/// What `transition` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum TransitionAction {
    Add,
    Remove,
}

/// What `skill` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum SkillAction {
    List,
    Show,
    Save,
    Remove,
}

/// Where a skill is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum SkillScope {
    Personal,
    Project,
}

/// Which layout `layout` makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum LayoutKind {
    Pip,
    Split,
    Grid,
    Full,
}

/// Where a picture-in-picture window goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum CornerChoice {
    Auto,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// A clip's voice cleanup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum VoiceChoice {
    Off,
    Noise,
    Voice,
}

/// A voice's Tone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum ToneChoice {
    Off,
    Auto,
}

/// A voice's Even out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum EvenChoice {
    Off,
    Light,
    Medium,
}

/// A setting switched on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum OnOff {
    On,
    Off,
}

/// The channels a clip plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum ChannelChoice {
    Left,
    Right,
    Both,
}

/// How strongly a voice cleanup works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum VoiceStrength {
    #[default]
    Light,
    Strong,
}

/// What `zoom` does to a piece of the main video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum ZoomKind {
    Punch,
    Push,
    Pull,
    Reset,
}

/// A kind of transition ("dip" still works for "black"; "none" removes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum TransitionKind {
    Dissolve,
    #[value(alias = "dip")]
    #[serde(alias = "dip")]
    Black,
    White,
    Wipe,
    Push,
    None,
}

impl TransitionKind {
    fn name(self) -> &'static str {
        match self {
            TransitionKind::Dissolve => "dissolve",
            TransitionKind::Black => "black",
            TransitionKind::White => "white",
            TransitionKind::Wipe => "wipe",
            TransitionKind::Push => "push",
            TransitionKind::None => "none",
        }
    }
}

/// How the sound meets at a cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum AudioCutKind {
    Straight,
    J,
    L,
}

/// What `version` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum VersionAction {
    List,
    New,
    Switch,
    Rename,
}

/// What `marker` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum MarkerAction {
    Add,
    Remove,
    Clear,
}

/// Which edge `trim` moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum Edge {
    Start,
    End,
}

/// Which side of the main video `side` switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum SideChoice {
    Sound,
    Picture,
    Both,
}

/// A caption style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum CaptionStyle {
    Outline,
    Shadow,
    Boxed,
    Highlight,
    Keywords,
    // The older names, still read: "bold" is the outline, "clean" and
    // "minimal" the shadow.
    #[value(hide = true)]
    #[schemars(skip)]
    Bold,
    #[value(hide = true)]
    #[schemars(skip)]
    Clean,
    #[value(hide = true)]
    #[schemars(skip)]
    Minimal,
}

impl CaptionStyle {
    fn name(self) -> &'static str {
        match self {
            CaptionStyle::Outline | CaptionStyle::Bold => "outline",
            CaptionStyle::Shadow | CaptionStyle::Clean | CaptionStyle::Minimal => "shadow",
            CaptionStyle::Boxed => "boxed",
            CaptionStyle::Highlight => "highlight",
            CaptionStyle::Keywords => "keywords",
        }
    }
}

/// Where captions sit in the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum CaptionPosition {
    UnderFace,
    Top,
    Bottom,
    // Still read, no longer offered: it sits on the speaker's chest or face.
    #[value(hide = true)]
    #[schemars(skip)]
    Middle,
}

impl CaptionPosition {
    fn name(self) -> &'static str {
        match self {
            CaptionPosition::UnderFace => "under-face",
            CaptionPosition::Top => "top",
            CaptionPosition::Middle => "middle",
            CaptionPosition::Bottom => "bottom",
        }
    }
}

/// The typeface captions are set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum CaptionFont {
    Default,
    Brand,
}

impl CaptionFont {
    fn name(self) -> &'static str {
        match self {
            CaptionFont::Default => "default",
            CaptionFont::Brand => "brand",
        }
    }
}

/// How captions are lettered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum CaptionCase {
    Spoken,
    Upper,
}

impl CaptionCase {
    fn name(self) -> &'static str {
        match self {
            CaptionCase::Spoken => "spoken",
            CaptionCase::Upper => "upper",
        }
    }
}

/// The colour of the word being spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum HighlightColor {
    Yellow,
    White,
    Green,
    Cyan,
}

impl HighlightColor {
    fn name(self) -> &'static str {
        match self {
            HighlightColor::Yellow => "yellow",
            HighlightColor::White => "white",
            HighlightColor::Green => "green",
            HighlightColor::Cyan => "cyan",
        }
    }
}

/// Export quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum Quality {
    Standard,
    High,
}

/// How `transcript` shows the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum TranscriptFormat {
    Lines,
    Words,
}

fn d_target() -> String {
    "16x9".into()
}
fn d_burn() -> CaptionsMode {
    CaptionsMode::Burn
}
fn d_lines() -> TranscriptFormat {
    TranscriptFormat::Lines
}
fn d_max_pause() -> f64 {
    analyze::DEFAULT_MAX_PAUSE
}
fn d_keep_pause() -> f64 {
    analyze::DEFAULT_KEEP_PAUSE
}

fn anchor_for(
    p: &Project,
    segs: &[TimelineSegment],
    word: &Option<String>,
    at: Option<f64>,
) -> Result<SourcePoint> {
    if word.is_some() && at.is_some() {
        return Err(invalid("give --at or --word, not both"));
    }
    if let Some(t) = at {
        let duration = segs.last().map(|s| s.out_end).unwrap_or(0.0);
        if !t.is_finite() || t < 0.0 {
            return Err(invalid("--at must be a time in seconds, 0 or more"));
        }
        if !segs.is_empty() && t > duration + 0.01 {
            return Err(invalid(format!(
                "--at {t} is past the end: the video is {duration:.2} s long"
            )));
        }
    }
    if let Some(w) = word {
        let (media_id, index) = parse_word_id(w)?;
        let transcript = p
            .transcript(&media_id)?
            .ok_or_else(|| conflict(format!("clip {media_id} isn't transcribed yet")))?;
        let word = transcript
            .words
            .get(index)
            .ok_or_else(|| not_found(format!("there's no word {w}")))?;
        return Ok(SourcePoint {
            media_id,
            time: word.start,
        });
    }
    layout::source_at(segs, at.unwrap_or(0.0).max(0.0)).ok_or_else(|| {
        conflict("the main video is empty. Put a video on V1 first: everything else is timed against it.")
    })
}

/// Check that FFmpeg, ffprobe, whisper.cpp and a speech model are available.
#[derive(Debug, Clone, Default, Args, Deserialize, JsonSchema)]
pub struct Doctor {}

impl Command for Doctor {
    const NAME: &'static str = "doctor";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        Ok(ctx.tools.report())
    }
}

/// Create a DenkoCut project for a folder of clips (or open it if one exists and add new files). Adds the media files directly inside the folder, reads each file's format and flags problems such as variable frame rate. Folders inside it are left alone; add specific files with `add`. The folder is created if it doesn't exist yet.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Init {
    /// Folder that contains the clips.
    pub folder: PathBuf,
    /// Start a new, empty project. Fails if the folder already has anything in it.
    #[arg(long)]
    #[serde(default)]
    pub new: bool,
    /// Leave the new videos out of the main video: each joins it when placed there (`place --track v1`). Without it, they join the main video in order.
    #[arg(long)]
    #[serde(default)]
    pub leave_out: bool,
}

impl Command for Init {
    const NAME: &'static str = "init";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let progress = |m: &str| ctx.say(m);
        let (mut project, outcome) = Project::init(
            &ctx.tools,
            &self.folder,
            self.new,
            self.leave_out,
            &progress,
        )?;
        // A new project starts with the person's saved answer on 16:9 captions.
        let saved = crate::brand::config_dir()
            .ok()
            .and_then(|dir| crate::captions::saved_horizontal_in(&dir));
        if outcome.created && saved == Some(false) {
            let op = Operation::SetCaptions {
                enabled: None,
                style: None,
                max_words: None,
                position: None,
                lines: None,
                case: None,
                size: None,
                highlight_word: None,
                highlight_color: None,
                follow_transcript: None,
                horizontal: Some(false),
                place_horizontal: None,
                place_vertical: None,
                box_color: None,
                box_text_color: None,
                emphasis_color: None,
                font: None,
            };
            let reason = "Your saved choice: no captions burned into 16:9 video";
            let id = project.propose(&ctx.author, reason, op)?;
            project.decide(&id, Decision::Apply, &ctx.author)?;
        }
        Ok(json!({
            "outcome": outcome,
            "status": status_json(&project)?,
        }))
    }
}

/// Add media files to a project from anywhere: inside its folder or any other. Files are referenced where they are, never copied. A folder adds the media files directly inside it. Reads each file's format like init.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Add {
    /// Project folder.
    pub project: PathBuf,
    /// Media files or folders to add.
    #[arg(required = true)]
    pub paths: Vec<PathBuf>,
    /// List the files that would be added (and the ones left out, with why), without reading them or changing the project: `would_add` and `skipped`.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
    /// Leave the new videos out of the main video: each joins it when placed there (`place --track v1`). Without it, they join the end of the main video.
    #[arg(long)]
    #[serde(default)]
    pub leave_out: bool,
}

impl Command for Add {
    const NAME: &'static str = "add";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        if self.paths.is_empty() {
            return Err(invalid("give at least one file or folder to add"));
        }
        let mut project = Project::open(&self.project)?;
        if self.dry_run {
            let (would_add, skipped) = project.would_add(&self.paths)?;
            return Ok(json!({ "dry_run": true, "would_add": would_add, "skipped": skipped }));
        }
        let progress = |m: &str| ctx.say(m);
        let outcome = project.add_media(&ctx.tools, &self.paths, self.leave_out, &progress)?;
        Ok(json!({"outcome": outcome, "status": status_json(&project)?}))
    }
}

/// Save a copy of the project in a new folder: the edit, its history, the agents, the transcripts and your saved conversations with them. The footage stays where it is, and the copy refers to the same files. Previews and exports are not copied. Fails if the folder exists and isn't empty.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct CopyProject {
    /// Project folder to copy.
    pub project: PathBuf,
    /// New folder for the copy. Created if it doesn't exist; it must be empty if it does.
    pub to: PathBuf,
    /// Say what would be copied, and check the new folder can take it, without copying.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for CopyProject {
    const NAME: &'static str = "copy";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let project = Project::open(&self.project)?;
        if self.dry_run {
            Project::check_copy_target(&self.to)?;
            return Ok(json!({
                "dry_run": true,
                "would_copy_to": self.to.display().to_string(),
                "copies": ["project.json", "history.jsonl", "edit.json", "agents.json", "notes.md", "index/", "conversations/"],
                "clips": project.file.media.len(),
            }));
        }
        let copy = project.save_copy(&self.to)?;
        Ok(json!({
            "project": copy.root.display().to_string(),
            "status": status_json(&copy)?,
        }))
    }
}

/// Project overview: clips, transcription status, the current edit's length and pending proposals. A clip's `transcribing` is true while it's being transcribed (the app transcribes in the background); `transcribe --media <id>` waits for it. Each clip's `speech_seconds` is the speech `transcribe --speech-only` heard in it (null until it's checked; under 1, it was left out as having no speech).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Status {
    /// Project folder (the folder of clips).
    pub project: PathBuf,
}

impl Command for Status {
    const NAME: &'static str = "status";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        status_json(&Project::open(&self.project)?)
    }
}

/// Show a media file's format (duration, size, frame rate, codecs) and any problems, for one file or every clip in a project.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Probe {
    /// A media file, or a project folder.
    pub path: PathBuf,
}

impl Command for Probe {
    const NAME: &'static str = "probe";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        if self.path.is_file() {
            return Ok(serde_json::to_value(probe::probe(&ctx.tools, &self.path)?)?);
        }
        let p = Project::open(&self.path)?;
        let items: Vec<Value> = p
            .file
            .media
            .iter()
            .map(|m| json!({"id": m.id, "file": m.path, "kind": m.kind, "info": m.info}))
            .collect();
        Ok(json!({ "clips": items }))
    }
}

/// Transcribe clips locally with whisper, with a timing for every word. Transcribes every clip with audio that isn't transcribed yet, unless --media is given. A clip being transcribed elsewhere (`status` shows `transcribing`) is waited for, then its transcript is used. `result`: {engine, transcribed[] ({media, words, language, skipped}; with --speech-only, {media, skipped: true, no_speech: true, speech_seconds} for a clip left out)}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Transcribe {
    /// Project folder.
    pub project: PathBuf,
    /// Only this clip (e.g. m1).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Spoken language code (e.g. en, hi, es). Detected automatically if omitted.
    #[arg(long)]
    #[serde(default)]
    pub language: Option<String>,
    /// The speech engine: "whisper", "parakeet-v2" or "parakeet-v3" (on this computer), "deepgram", "assemblyai" or "elevenlabs" (in the cloud, with the person's own key), or "denkocut" (DenkoCut's cloud, paid in DenkoCut AI credits by the minute of sound, with the person signed in on Creator or up). The one chosen in `transcription` if omitted (Whisper when none is). An agent can use a cloud service only when the person chose it (else `conflict`).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub engine: Option<transcribe::SpeechEngine>,
    /// Names and words to spell right, separated by commas (e.g. "DenkoCut, Tauri"), added to those saved in `transcription`. Not used by Parakeet.
    #[arg(long)]
    #[serde(default)]
    pub terms: Option<String>,
    /// Transcribe again even if a transcript exists.
    #[arg(long)]
    #[serde(default)]
    pub force: bool,
    /// Leave out clips where no one speaks (music, background sound): a small speech check (Silero VAD, on this computer, about 2 s per 10 minutes) runs first, and a clip with under a second of speech gets no transcript. Its result is kept, so a clip is checked once. Without the check (it comes with each engine's download), every clip is transcribed. Use it before transcribing a whole folder, never when the person asked for one clip. A dry run uses only results already kept.
    #[arg(long)]
    #[serde(default)]
    pub speech_only: bool,
    /// Run the speech programs below normal priority, for work nobody is waiting on (the app's automatic pass), so they never slow what the person is doing.
    #[arg(long)]
    #[serde(default)]
    pub low_priority: bool,
    /// List the clips that would be transcribed, with their lengths and where their sound would go, without transcribing.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Transcribe {
    const NAME: &'static str = "transcribe";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let settings = match crate::brand::config_dir() {
            Ok(dir) => speech_settings::load_from(&dir)?,
            Err(_) => speech_settings::SpeechSettings::default(),
        };
        let engine = self.engine.unwrap_or_else(|| settings.engine(&ctx.tools));
        if engine.is_cloud()
            && ctx.author.kind != AuthorKind::Human
            && settings.engine != Some(engine)
        {
            return Err(conflict(format!(
                "only the person can choose to send their clips' sound to {}. Ask them to choose it in the Transcript panel's engine menu.",
                engine.label()
            )));
        }
        let terms = speech_settings::parse_terms(&format!(
            "{},{}",
            settings.terms.join(","),
            self.terms.as_deref().unwrap_or("")
        ));
        let ids: Vec<String> = match &self.media {
            Some(m) => vec![p.media(m)?.id.clone()],
            None => p
                .file
                .media
                .iter()
                .filter(|m| m.info.has_audio && m.kind != MediaKind::Image)
                .map(|m| m.id.clone())
                .collect(),
        };
        let mut results = Vec::new();
        let mut would = Vec::new();
        for id in ids {
            // A clip another process is transcribing (the app's background
            // pass, another agent) is waited for, then its transcript is used.
            let _transcribing = if self.dry_run || (!self.force && p.transcript(&id)?.is_some()) {
                None
            } else {
                Some(p.lock_transcribing(&id, || {
                    ctx.say(&format!(
                        "Waiting for {id}: it's being transcribed elsewhere ..."
                    ))
                })?)
            };
            if !self.force {
                if let Some(t) = p.transcript(&id)? {
                    results.push(json!({"media": id, "words": t.words.len(), "language": t.language, "skipped": true}));
                    continue;
                }
            }
            let item = p.media(&id)?;
            if self.speech_only {
                let heard = if self.dry_run {
                    p.speech(&id)?
                } else {
                    transcribe::speech_seconds(&ctx.tools, &p, &id, self.low_priority)?
                };
                if let Some(seconds) = heard.filter(|&s| s < transcribe::SPEECH_MIN) {
                    results.push(json!({"media": id, "skipped": true, "no_speech": true, "speech_seconds": seconds}));
                    continue;
                }
            }
            if self.dry_run {
                would.push(json!({"media": id, "file": item.path, "duration": item.info.duration}));
                continue;
            }
            ctx.say(&format!(
                "Transcribing {} ({}) ...",
                item.path,
                clock(item.info.duration)
            ));
            let t = transcribe::transcribe(
                &ctx.tools,
                &p,
                &id,
                self.language.as_deref(),
                engine,
                &terms,
                self.low_priority,
            )?;
            results.push(json!({"media": id, "words": t.words.len(), "language": t.language, "skipped": false}));
        }
        if self.dry_run {
            let runs = if engine == transcribe::SpeechEngine::Denkocut {
                "sends each clip's sound (not its picture) to DenkoCut, which takes DenkoCut AI credits for each minute of sound".to_string()
            } else if engine.is_cloud() {
                format!("sends each clip's sound (not its picture) to {0}, which bills your {0} account by the minute", engine.label())
            } else {
                format!(
                    "on this computer, with {}; nothing is uploaded and it costs nothing",
                    engine.label()
                )
            };
            return Ok(json!({
                "dry_run": true,
                "engine": engine.name(),
                "would_transcribe": would,
                "transcribed": results,
                "runs": runs,
            }));
        }
        Ok(json!({ "engine": engine.name(), "transcribed": results }))
    }
}

/// Show the transcript with word ids and times, marking words the current edit removes. Use the word ids with cut and restore.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct TranscriptView {
    /// Project folder.
    pub project: PathBuf,
    /// Only this clip (e.g. m1).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// "lines" (readable lines with word-id ranges) or "words" (every word as data).
    #[arg(long, value_enum, default_value_t = TranscriptFormat::Lines)]
    #[serde(default = "d_lines")]
    pub format: TranscriptFormat,
}

impl Command for TranscriptView {
    const NAME: &'static str = "transcript";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let (text, media) = transcript_lines(&p, &edit, self.media.as_deref())?;
        if self.format == TranscriptFormat::Words {
            Ok(json!({ "media": media }))
        } else {
            Ok(json!({ "text": text }))
        }
    }
}

/// First pass in one step: transcribe every clip, find pauses, filler words, repeated takes and clips without speech, and create clean-up proposals. Nothing is applied unless --apply is given.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Analyze {
    /// Project folder.
    pub project: PathBuf,
    /// Spoken language code. Detected automatically if omitted.
    #[arg(long)]
    #[serde(default)]
    pub language: Option<String>,
    /// Apply the clean-up proposals straight away.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Say which clips would be transcribed and searched for pauses, with their lengths, without doing it.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Analyze {
    const NAME: &'static str = "analyze";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let transcribed = Transcribe {
            project: self.project.clone(),
            media: None,
            language: self.language,
            engine: None,
            terms: None,
            force: false,
            speech_only: false,
            low_priority: false,
            dry_run: self.dry_run,
        }
        .run(ctx)?;
        let p = Project::open(&self.project)?;
        if self.dry_run {
            let mut pauses = Vec::new();
            for m in p
                .file
                .media
                .iter()
                .filter(|m| m.info.has_audio && m.kind == MediaKind::Video)
            {
                if p.silences(&m.id)?.is_none() {
                    pauses
                        .push(json!({"media": m.id, "file": m.path, "duration": m.info.duration}));
                }
            }
            return Ok(json!({
                "dry_run": true,
                "would_transcribe": transcribed["would_transcribe"],
                "would_find_pauses_in": pauses,
                "then": "proposes a clean-up of long pauses, filler words, repeated takes and clips without speech; nothing is applied without --apply",
                "runs": transcribed["runs"],
            }));
        }
        for m in p
            .file
            .media
            .iter()
            .filter(|m| m.info.has_audio && m.kind == MediaKind::Video)
        {
            if p.silences(&m.id)?.is_none() {
                ctx.say(&format!("Finding pauses in {} ...", m.path));
                analyze::analyze_pauses(&ctx.tools, &p, &m.id)?;
            }
            let progress = |text: &str| ctx.say(text);
            waveform::ensure_peaks(&ctx.tools, &p, &m.id, &progress)?;
        }
        let faces = find_faces(ctx, &p, None);
        let looked = look_through(ctx, &p);
        let cleaned = Clean {
            project: self.project,
            apply: self.apply,
            max_pause: d_max_pause(),
            keep_pause: d_keep_pause(),
            no_pauses: false,
            no_fillers: false,
            no_retakes: false,
        }
        .run(ctx)?;
        Ok(
            json!({ "transcription": transcribed["transcribed"], "faces": faces, "looked_through": looked, "proposals": cleaned["proposals"], "planned_duration": cleaned["planned_duration"] }),
        )
    }
}

fn find_faces(ctx: &Ctx, p: &Project, only: Option<&str>) -> Vec<Value> {
    if ctx.tools.face_model.is_none() {
        return Vec::new();
    }
    let progress = |text: &str| ctx.say(text);
    p.file
        .media
        .iter()
        .filter(|m| m.kind == MediaKind::Video && m.info.has_video)
        .filter(|m| only.is_none_or(|id| id == m.id))
        .map(|m| match crate::faces::ensure(&ctx.tools, p, &m.id, &progress) {
            Ok(found) => json!({
                "media": m.id,
                "file": m.path,
                "frames": found.samples.len(),
                "frames_with_a_face": found.samples.iter().filter(|s| !s.faces.is_empty()).count(),
            }),
            Err(e) => json!({ "media": m.id, "file": m.path, "error": e.to_string() }),
        })
        .collect()
}

fn look_through(ctx: &Ctx, p: &Project) -> Vec<Value> {
    let Ok(dir) = ctx.tools.find_model() else {
        return Vec::new();
    };
    let todo: Vec<&crate::model::MediaItem> = p
        .file
        .media
        .iter()
        .filter(|m| crate::find::lookable(p, &m.id) && crate::find::cached(p, &m.id).is_none())
        .collect();
    if todo.is_empty() {
        return Vec::new();
    }
    let mut model = crate::find::Model::new(dir);
    let progress = |text: &str| ctx.say(text);
    todo.iter()
        .map(
            |m| match crate::find::ensure(&ctx.tools, &mut model, p, &m.id, &progress) {
                Ok(looks) => json!({ "media": m.id, "file": m.path, "frames": looks.frames.len() }),
                Err(e) => json!({ "media": m.id, "file": m.path, "error": e.to_string() }),
            },
        )
        .collect()
}

fn d_find_limit() -> usize {
    8
}

/// Find footage by what's in it, in the project's own videos and stills, on this computer: --text "a hand pouring coffee" (plain English), or --moment mo3 to search for a moment's brief (the clip its words come from is left out, so it finds B-roll to cut to). Each file is looked through once (a frame every 2 s; `analyze` does it too), then searches are quick. The first search downloads the model it needs from its publisher on Hugging Face (CLIP ViT-B/32, 155 MB), checks it and keeps it with DenkoCut's models. `result.shots[]`, best first: `media`, `file`, `from` and `to` (the shot around the best frame, seconds of the file: what `place --media --from --length` takes), `at` (the best frame), `score` (how well it matches; compare scores within one search, they aren't percentages), `in_edit` (the main video already uses some of it) and `still` (a JPEG of the best frame, to check it). With neither --text nor --moment it only looks through what hasn't been, and says what it looked at.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct FindCmd {
    /// Project folder.
    pub project: PathBuf,
    /// What to look for, in plain English ("the city at night", "a dog running on a beach").
    #[arg(long)]
    #[serde(default)]
    pub text: Option<String>,
    /// Search for this moment's brief instead (its id, e.g. mo3).
    #[arg(long)]
    #[serde(default)]
    pub moment: Option<String>,
    /// How many shots to give, 1 to 50.
    #[arg(long, default_value_t = 8)]
    #[serde(default = "d_find_limit")]
    pub limit: usize,
}

impl Command for FindCmd {
    const NAME: &'static str = "find";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let (query, leave_out) = match (&self.text, &self.moment) {
            (Some(t), None) if !t.trim().is_empty() => (t.trim().to_string(), None),
            (None, Some(id)) => {
                let m = crate::moments::find(&p, id)?;
                let media = m.words.split('.').next().unwrap_or_default().to_string();
                (m.brief.clone(), Some(media))
            }
            (None, None) => return Ok(json!({ "looked_through": look_through(ctx, &p) })),
            _ => {
                return Err(invalid(
                    "give --text (what to look for) or --moment, not both",
                ))
            }
        };
        if !(1..=50).contains(&self.limit) {
            return Err(invalid("--limit must be between 1 and 50"));
        }
        let dir = match ctx.tools.find_model() {
            Ok(dir) => dir.to_path_buf(),
            Err(_) => {
                use crate::speech_models::{download, downloads_dir, FIND_MODEL};
                let models = downloads_dir()?;
                let progress = |m: &str| ctx.say(m);
                download(&FIND_MODEL, "the footage-search model", &models, &progress)?;
                FIND_MODEL.path_in(&models)
            }
        };
        let mut model = crate::find::Model::new(&dir);
        let wanted = model.embed_text(&query)?;
        let progress = |text: &str| ctx.say(text);
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let mut found: Vec<Value> = Vec::new();
        for m in &p.file.media {
            if !crate::find::lookable(&p, &m.id) || leave_out.as_deref() == Some(m.id.as_str()) {
                continue;
            }
            let looks = crate::find::ensure(&ctx.tools, &mut model, &p, &m.id, &progress)?;
            let changes = if m.kind == MediaKind::Image {
                Vec::new()
            } else {
                crate::shots::scene_changes(&ctx.tools, &p, &m.id)?
            };
            let mut best: Vec<(f64, f64, f64, f64)> = Vec::new();
            for f in &looks.frames {
                let score = crate::find::score(&wanted, &f.v);
                let from = changes
                    .iter()
                    .copied()
                    .filter(|c| *c <= f.t)
                    .fold(0.0, f64::max);
                let to = changes
                    .iter()
                    .copied()
                    .filter(|c| *c > f.t)
                    .fold(m.info.duration, f64::min);
                match best.iter_mut().find(|b| (b.0 - from).abs() < 1e-6) {
                    Some(b) if b.3 >= score => {}
                    Some(b) => *b = (from, to, f.t, score),
                    None => best.push((from, to, f.t, score)),
                }
            }
            for (from, to, at, score) in best {
                let in_edit = segs
                    .iter()
                    .any(|s| s.media_id == m.id && s.src_start < to && s.src_end > from);
                found.push(json!({
                    "media": m.id,
                    "file": m.path,
                    "from": crate::util::round3(from),
                    "to": crate::util::round3(to),
                    "at": at,
                    "score": crate::util::round3(score),
                    "in_edit": in_edit,
                }));
            }
        }
        found.sort_by(|a, b| {
            b["score"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["score"].as_f64().unwrap_or(0.0))
        });
        found.truncate(self.limit);
        for shot in &mut found {
            let media = shot["media"].as_str().unwrap_or_default().to_string();
            let at = shot["at"].as_f64().unwrap_or(0.0);
            shot["still"] = json!(crate::find::still(&ctx.tools, &p, &media, at)?
                .display()
                .to_string());
        }
        Ok(json!({ "query": query, "shots": found }))
    }
}

/// Find the faces in videos, on this computer (nothing is uploaded, and only boxes are kept). Once a second it notes where each face is, so a 9:16 export frames each shot on its face, captions move off a face they'd cover and `zoom` centres on it. `analyze` does this too. With --media, answers with every frame's faces: `samples[]` of `t` (seconds of the file) and `faces[]` of `x`, `y`, `w`, `h` (fractions of the picture, from its top left) and `score`, largest first.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct FacesCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Only this video (its id, e.g. m2), with every frame's faces.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
}

impl Command for FacesCmd {
    const NAME: &'static str = "faces";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        ctx.tools.face_model()?;
        if let Some(id) = &self.media {
            let progress = |text: &str| ctx.say(text);
            let found = crate::faces::ensure(&ctx.tools, &p, id, &progress)?;
            return Ok(json!({ "media": id, "every": found.every, "samples": found.samples }));
        }
        Ok(json!({ "videos": find_faces(ctx, &p, None) }))
    }
}

/// Find pauses, filler words (um, uh), repeated takes and clips without speech, and create proposals to clean them up. Needs transcripts.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Clean {
    /// Project folder.
    pub project: PathBuf,
    /// Apply the new proposals straight away.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Pauses longer than this many seconds are shortened.
    #[arg(long, default_value_t = analyze::DEFAULT_MAX_PAUSE)]
    #[serde(default = "d_max_pause")]
    pub max_pause: f64,
    /// Seconds of each pause to keep on both sides.
    #[arg(long, default_value_t = analyze::DEFAULT_KEEP_PAUSE)]
    #[serde(default = "d_keep_pause")]
    pub keep_pause: f64,
    /// Don't touch pauses.
    #[arg(long)]
    #[serde(default)]
    pub no_pauses: bool,
    /// Don't touch filler words.
    #[arg(long)]
    #[serde(default)]
    pub no_fillers: bool,
    /// Don't look for repeated takes.
    #[arg(long)]
    #[serde(default)]
    pub no_retakes: bool,
}

impl Command for Clean {
    const NAME: &'static str = "clean";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let mut p = Project::open(&self.project)?;
        let opts = CleanOptions {
            max_pause: self.max_pause,
            keep_pause: self.keep_pause,
            pauses: !self.no_pauses,
            fillers: !self.no_fillers,
            retakes: !self.no_retakes,
            no_speech: true,
        };
        let created = analyze::clean(&ctx.tools, &mut p, &opts, &ctx.author)?;
        for c in &created {
            if ctx.applies(self.apply, &p.proposal(&c.id)?.operation) {
                p.decide(&c.id, Decision::Apply, &ctx.author)?;
            }
        }
        let edit = p.edit()?;
        let views: Result<Vec<Value>> = created.iter().map(|c| proposal_json(&p, &c.id)).collect();
        Ok(json!({ "proposals": views?, "planned_duration": render::snapped_duration(&p, &edit) }))
    }
}

/// Propose removing part of a clip, either by word ids (e.g. m1.w10..m1.w15) or by time (--media m1 --from 3.2 --to 5.0). Applied straight away only with --apply. Like every change to the main video, the answer has `notes` when it leaves a flash or a jump cut in footage without speech.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Cut {
    /// Project folder.
    pub project: PathBuf,
    /// Word id or range, e.g. m1.w10 or m1.w10..m1.w15.
    #[arg(long)]
    #[serde(default)]
    pub words: Option<String>,
    /// Clip id, when cutting by time.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Start time in seconds (with --media).
    #[arg(long)]
    #[serde(default)]
    pub from: Option<f64>,
    /// End time in seconds (with --media).
    #[arg(long)]
    #[serde(default)]
    pub to: Option<f64>,
    /// With --media: move --from and --to onto a shot change of the file when one is within half a second, so the cut leaves no flash of a shot.
    #[arg(long)]
    #[serde(default)]
    pub snap_to_shots: bool,
    /// Why this change helps (shown to the person reviewing it).
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Cut {
    const NAME: &'static str = "cut";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let (from, to) = match (&self.media, self.from, self.to, self.snap_to_shots) {
            (Some(m), Some(a), Some(b), true) => {
                let (a, b) = crate::cut_notes::snap(&ctx.tools, &p, m, a, b);
                (Some(a), Some(b))
            }
            _ => (self.from, self.to),
        };
        let (range, what) = target_range(&p, &self.words, &self.media, from, to)?;
        let reason = self.reason.unwrap_or_else(|| format!("Remove \"{what}\""));
        let op = Operation::RemoveRanges {
            ranges: vec![range],
            label: "manual".into(),
        };
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Propose bringing back removed footage, by word ids or by time. Applied straight away only with --apply.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Restore {
    /// Project folder.
    pub project: PathBuf,
    /// Word id or range, e.g. m1.w10..m1.w15.
    #[arg(long)]
    #[serde(default)]
    pub words: Option<String>,
    /// Clip id, when restoring by time.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Start time in seconds (with --media).
    #[arg(long)]
    #[serde(default)]
    pub from: Option<f64>,
    /// End time in seconds (with --media).
    #[arg(long)]
    #[serde(default)]
    pub to: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Restore {
    const NAME: &'static str = "restore";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let (range, what) = target_range(&p, &self.words, &self.media, self.from, self.to)?;
        let reason = self
            .reason
            .unwrap_or_else(|| format!("Bring back \"{what}\""));
        propose_maybe_apply(
            ctx,
            &mut p,
            &reason,
            Operation::RestoreRanges {
                ranges: vec![range],
            },
            self.apply,
        )
    }
}

/// Propose including or leaving out a whole clip, or trimming its in and out points.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Clip {
    /// Project folder.
    pub project: PathBuf,
    /// Clip id, e.g. m2.
    #[arg(long)]
    pub media: String,
    /// Include the clip in the edit.
    #[arg(long)]
    #[serde(default)]
    pub include: bool,
    /// Leave the clip out of the edit.
    #[arg(long)]
    #[serde(default)]
    pub leave_out: bool,
    /// New in point in seconds (--from works too, as in cut and restore).
    #[arg(long, alias = "from")]
    #[serde(default, alias = "from")]
    pub start: Option<f64>,
    /// New out point in seconds (--to works too).
    #[arg(long, alias = "to")]
    #[serde(default, alias = "to")]
    pub end: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Clip {
    const NAME: &'static str = "clip";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let item = p.media(&self.media)?;
        let op = if self.start.is_some() || self.end.is_some() {
            let edit = p.edit()?;
            let current = edit.clips.iter().find(|c| c.media_id == self.media);
            let start = self.start.or(current.map(|c| c.start)).unwrap_or(0.0);
            let end = self
                .end
                .or(current.map(|c| c.end))
                .unwrap_or(item.info.duration);
            if end <= start {
                return Err(invalid("the out point must be after the in point"));
            }
            Operation::SetClipBounds {
                media_id: self.media.clone(),
                start,
                end: end.min(item.info.duration),
            }
        } else if self.include != self.leave_out {
            Operation::SetClipEnabled {
                media_id: self.media.clone(),
                enabled: self.include,
            }
        } else {
            return Err(invalid("give --include, --leave-out, or --from/--to"));
        };
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Propose caption settings: on or off (--enabled true or false; --on and --off work too), style, position, lines, case, size, the spoken-word highlight, the boxed style's colours, words per caption, and whether written caption text gives way when its words change. Settings left out stay as they are.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Captions {
    /// Project folder.
    pub project: PathBuf,
    /// Turn captions on.
    #[arg(long)]
    #[serde(default)]
    pub on: bool,
    /// Turn captions off.
    #[arg(long)]
    #[serde(default)]
    pub off: bool,
    /// Turn captions on (true) or off (false), like the other on/off settings.
    #[arg(long)]
    #[serde(default)]
    pub enabled: Option<bool>,
    /// "outline" (bold with a thin dark outline and a soft shadow, the default), "shadow" (bold with a wide soft shadow, no outline), "boxed" (on a box, see --box-color), "highlight" (the outline, with the word being spoken in --highlight-color) or "keywords" (the outline, with a number or a name picked out in the emphasis colour about three times a minute; `emphasis` adds words or takes picked ones away).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub style: Option<CaptionStyle>,
    /// Words per caption on vertical video (horizontal shows up to twice as many), 1 to 12.
    #[arg(long)]
    #[serde(default)]
    pub max_words: Option<u32>,
    /// "under-face" (the default: on vertical video, a little under the speaker's face, between half and 65% of the way down; at the bottom when there is no face, as on horizontal video), "bottom" or "top". Captions that would cover a face move to the other of the bottom and the top.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub position: Option<CaptionPosition>,
    /// Lines per caption: 1, 2, or 0 for automatic (wrap only when too wide, the default).
    #[arg(long)]
    #[serde(default)]
    pub lines: Option<u32>,
    /// "spoken" (as transcribed, the default) or "upper" (all capitals).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub case: Option<CaptionCase>,
    /// Text size in percent of the default, 50 to 200.
    #[arg(long)]
    #[serde(default)]
    pub size: Option<u32>,
    /// Also colour the word being spoken on the outline, shadow or boxed style (true or false); the highlight style always does.
    #[arg(long)]
    #[serde(default)]
    pub highlight_word: Option<bool>,
    /// The spoken word's colour: "yellow" (the default), "white", "green" or "cyan".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub highlight_color: Option<HighlightColor>,
    /// true (the default): a caption whose words change goes back to the transcript's words, dropping text written with caption-text. false keeps written text.
    #[arg(long)]
    #[serde(default)]
    pub follow_transcript: Option<bool>,
    /// Burn captions into horizontal (16:9) video too: true (the default) or false (16:9 keeps only the SRT file). Vertical video shows them whenever captions are on.
    #[arg(long)]
    #[serde(default)]
    pub horizontal: Option<bool>,
    /// Where captions sit on 16:9 video, as the person drags them in the preview: their middle, in percent of the frame's height from the top, 5 to 95 (85 is low, 50 the middle). 0 puts them back at --position. A place set here stays put: captions aren't moved off faces.
    #[arg(long)]
    #[serde(default)]
    pub place_horizontal: Option<f64>,
    /// The same for vertical video (9:16 and 4:5).
    #[arg(long)]
    #[serde(default)]
    pub place_vertical: Option<f64>,
    /// The "boxed" style's box colour: "#rrggbb", or "#rrggbbaa" to see through it ("#000000a6", 65% black, is the default).
    #[arg(long)]
    #[serde(default)]
    pub box_color: Option<String>,
    /// The "boxed" style's text colour: "#rrggbb" or "#rrggbbaa" ("#ffffff" is the default).
    #[arg(long)]
    #[serde(default)]
    pub box_text_color: Option<String>,
    /// The colour of words marked with `emphasis`: "#rrggbb", or "brand" for the brand kit's accent (the default; yellow without a kit).
    #[arg(long)]
    #[serde(default)]
    pub emphasis_color: Option<String>,
    /// "default" (Arial) or "brand" (the brand kit's font, when it has one).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub font: Option<CaptionFont>,
    /// With --horizontal: keep it as the person's answer for new projects on this computer, once they've said how they want 16:9 video (`status`'s `horizontal_captions_saved`).
    #[arg(long)]
    #[serde(default)]
    pub remember: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

fn hex_color(flag: &str, value: Option<String>) -> Result<Option<String>> {
    let Some(v) = value else { return Ok(None) };
    let digits = v.trim().strip_prefix('#').unwrap_or("");
    if !matches!(digits.len(), 6 | 8) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid(format!(
            "{flag} must be a hex colour, \"#rrggbb\" or \"#rrggbbaa\" (got \"{v}\")"
        )));
    }
    Ok(Some(format!("#{}", digits.to_ascii_lowercase())))
}

impl Command for Captions {
    const NAME: &'static str = "captions";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let switch = match (self.on, self.off) {
            (true, true) => return Err(invalid("give --on or --off, not both")),
            (true, false) => Some(true),
            (false, true) => Some(false),
            (false, false) => None,
        };
        let enabled = match (switch, self.enabled) {
            (Some(a), Some(b)) if a != b => {
                return Err(invalid(
                    "--enabled disagrees with --on/--off: give one of them",
                ))
            }
            (a, b) => a.or(b),
        };
        if let Some(l) = self.lines {
            if l > 2 {
                return Err(invalid("--lines must be 1, 2, or 0 for automatic"));
            }
        }
        if let Some(s) = self.size {
            if !(50..=200).contains(&s) {
                return Err(invalid("--size must be 50 to 200 (percent)"));
            }
        }
        for (flag, y) in [
            ("--place-horizontal", self.place_horizontal),
            ("--place-vertical", self.place_vertical),
        ] {
            if y.is_some_and(|y| y != 0.0 && !(5.0..=95.0).contains(&y)) {
                return Err(invalid(format!(
                    "{flag} must be 5 to 95 (percent of the height from the top), or 0 to follow --position"
                )));
            }
        }
        let op = Operation::SetCaptions {
            enabled,
            style: self.style.map(|s| s.name().to_string()),
            max_words: self.max_words,
            position: self.position.map(|x| x.name().to_string()),
            lines: self.lines,
            case: self.case.map(|x| x.name().to_string()),
            size: self.size,
            highlight_word: self.highlight_word,
            highlight_color: self.highlight_color.map(|x| x.name().to_string()),
            follow_transcript: self.follow_transcript,
            horizontal: self.horizontal,
            place_horizontal: self.place_horizontal,
            place_vertical: self.place_vertical,
            box_color: hex_color("--box-color", self.box_color)?,
            box_text_color: hex_color("--box-text-color", self.box_text_color)?,
            emphasis_color: match self.emphasis_color.as_deref().map(str::trim) {
                Some("brand") => Some(String::new()),
                other => hex_color("--emphasis-color", other.map(String::from))?,
            },
            font: self.font.map(|f| f.name().to_string()),
        };
        let nothing = Operation::SetCaptions {
            enabled: None,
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
        };
        if op == nothing {
            return Err(invalid(
                "nothing to change: give --enabled true|false, --style, --position, --place-horizontal, --place-vertical, --lines, --case, --size, --highlight-word, --highlight-color, --box-color, --box-text-color, --emphasis-color, --font, --follow-transcript, --horizontal or --max-words",
            ));
        }
        if self.remember && self.horizontal.is_none() {
            return Err(invalid(
                "--remember keeps the --horizontal answer: give --horizontal true|false",
            ));
        }
        let mut p = Project::open(&self.project)?;
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        if let (true, Some(on)) = (self.remember, self.horizontal) {
            crate::captions::save_horizontal_in(&crate::brand::config_dir()?, on)?;
            out["remembered"] = json!({ "horizontal": on });
        }
        Ok(out)
    }
}

/// Write other text on one caption (--cue with --text), or bring back the transcript's words (--reset). The caption keeps its time and stays with its words when the edit changes elsewhere; while captions follow the transcript (the default), changing its words brings the transcript's words back. Caption ids come from `timeline` (captions.cues[].id, e.g. c-m1.w12).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct CaptionTextCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The caption's id, from `timeline` (e.g. c-m1.w12).
    #[arg(long)]
    pub cue: String,
    /// The text to show. A line break (or a typed "\n") starts a new line.
    #[arg(long)]
    #[serde(default)]
    pub text: Option<String>,
    /// Show the transcript's words again.
    #[arg(long)]
    #[serde(default)]
    pub reset: bool,
    /// "16x9", "9x16", "1x1" or "4x5": the shape whose captions the id comes from (each groups words differently), as `timeline --target`.
    #[arg(long, default_value = "16x9")]
    #[serde(default = "d_target")]
    pub target: String,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for CaptionTextCmd {
    const NAME: &'static str = "caption-text";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let text = match (&self.text, self.reset) {
            (Some(_), true) => return Err(invalid("give --text or --reset, not both")),
            (None, false) => return Err(invalid("give --text <new text>, or --reset")),
            (Some(t), false) => {
                // A typed "\n" (as from a shell) is a line break too.
                let t = t.replace("\\n", "\n");
                let t = t
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if t.is_empty() {
                    return Err(invalid(
                        "--text is empty. To show the transcript's words again, use --reset",
                    ));
                }
                if t.chars().count() > 300 {
                    return Err(invalid("--text is longer than 300 characters"));
                }
                Some(t)
            }
            (None, true) => None,
        };
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        // The id comes from one format's captions; look there first.
        let first = crate::graphics::frame_target(&p, &self.target)?;
        let mut cue = None;
        for t in std::iter::once(&first).chain(p.file.targets.iter()) {
            let cues = crate::captions::build_cues(&p, &edit, &segs, t.width, t.height)?;
            if let Some(c) = cues.into_iter().find(|c| c.id == self.cue) {
                cue = Some(c);
                break;
            }
        }
        let cue = cue.ok_or_else(|| {
            not_found(format!(
                "no caption with id '{}'. `timeline --json` lists them under captions.cues",
                self.cue
            ))
        })?;
        if text.is_none() && !cue.edited {
            return Err(conflict(format!(
                "caption {} already shows the transcript's words",
                cue.id
            )));
        }
        let first_word = cue
            .words
            .first()
            .ok_or_else(|| not_found(format!("caption {} has no words", cue.id)))?;
        let (media_id, index) = parse_word_id(first_word)?;
        let time = p
            .transcript(&media_id)?
            .and_then(|t| t.words.get(index).map(|w| w.start))
            .ok_or_else(|| not_found(format!("word {first_word} isn't in the transcript")))?;
        let op = Operation::SetCaptionText {
            at: SourcePoint { media_id, time },
            words: cue.words.clone(),
            text,
        };
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

fn transcript_words(p: &Project, spec: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (a, b) = part.split_once("..").unwrap_or((part, part));
        let (media, from) = parse_word_id(a)?;
        let (other, to) = parse_word_id(b)?;
        if media != other || to < from {
            return Err(invalid(format!(
                "'{part}' isn't a run of words in one clip (like m1.w12..m1.w14)"
            )));
        }
        let count = p.transcript(&media)?.map_or(0, |t| t.words.len());
        if to >= count {
            return Err(not_found(format!(
                "word {media}.w{to} isn't in the transcript. `transcript` lists the word ids"
            )));
        }
        for i in from..=to {
            let id = format!("{media}.w{i}");
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    if out.is_empty() {
        return Err(invalid("give word ids, like --words m1.w12,m1.w13"));
    }
    Ok(out)
}

/// Mark words for emphasis in captions: they show in the emphasis colour (`captions --emphasis-color`, the brand kit's accent by default) and the rest of their caption stays as it is. Mark the one short phrase a sentence turns on (a number, a result, a name): at most one phrase a caption and about three a minute, or nothing stands out (`check`'s `caption_notes` warns). --off takes the marks away, including words the "keywords" style picked, which it then leaves alone. Marks stay with the words wherever their captions fall, and Undo takes them back like any change.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct EmphasisCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Word ids from `transcript`: comma-separated (m1.w12,m1.w13) or a run in one clip (m1.w12..m1.w14).
    #[arg(long)]
    pub words: String,
    /// Take the marks away instead.
    #[arg(long)]
    #[serde(default)]
    pub off: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for EmphasisCmd {
    const NAME: &'static str = "emphasis";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let words = transcript_words(&p, &self.words)?;
        let edit = p.edit()?;
        let marked = words.iter().filter(|w| edit.emphasis.contains(w)).count();
        // Words the "keywords" style picks aren't marked, but can be taken away.
        let picks = edit.captions.style == "keywords";
        if self.off
            && marked == 0
            && (!picks || words.iter().all(|w| edit.emphasis_off.contains(w)))
        {
            return Err(conflict("none of these words is marked for emphasis"));
        }
        if !self.off && marked == words.len() {
            return Err(conflict("these words are already marked for emphasis"));
        }
        let op = Operation::SetEmphasis {
            words,
            on: !self.off,
        };
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Decide by hand where a caption ends: --after m1.w12 ends a caption after that word; --join c-m1.w10 shows that caption and the next one as one; --clear m1.w12 lets captions fall as they would after that word again. Use it when the automatic break splits a phrase, a name or a number from its unit. Kept with the words, on every format, and undone like any change.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct CaptionBreakCmd {
    /// Project folder.
    pub project: PathBuf,
    /// End a caption after this word (its id from `transcript`, e.g. m1.w12).
    #[arg(long)]
    #[serde(default)]
    pub after: Option<String>,
    /// Show this caption (its id from `timeline`, e.g. c-m1.w10) and the next one as one.
    #[arg(long)]
    #[serde(default)]
    pub join: Option<String>,
    /// Take away an end or a join set after this word.
    #[arg(long)]
    #[serde(default)]
    pub clear: Option<String>,
    /// "16x9", "9x16", "1x1" or "4x5": the shape whose captions --join's id comes from, as `timeline --target`.
    #[arg(long, default_value = "16x9")]
    #[serde(default = "d_target")]
    pub target: String,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for CaptionBreakCmd {
    const NAME: &'static str = "caption-break";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let (word, kind) = match (&self.after, &self.join, &self.clear) {
            (Some(w), None, None) => (one_word(&p, w)?, Some("end")),
            (None, Some(cue), None) => {
                let segs = render::segments(&p, &edit);
                let first = crate::graphics::frame_target(&p, &self.target)?;
                let mut found = None;
                for t in std::iter::once(&first).chain(p.file.targets.iter()) {
                    let cues = crate::captions::build_cues(&p, &edit, &segs, t.width, t.height)?;
                    if let Some(i) = cues.iter().position(|c| &c.id == cue) {
                        found = Some((cues[i].clone(), cues.get(i + 1).is_some()));
                        break;
                    }
                }
                let (c, has_next) = found.ok_or_else(|| {
                    not_found(format!(
                        "no caption with id '{cue}'. `timeline --json` lists them under captions.cues"
                    ))
                })?;
                if !has_next {
                    return Err(conflict(format!(
                        "caption {cue} is the last one: nothing follows it to join"
                    )));
                }
                let last = c
                    .words
                    .last()
                    .ok_or_else(|| not_found(format!("caption {cue} has no words")))?;
                (last.clone(), Some("join"))
            }
            (None, None, Some(w)) => {
                let w = one_word(&p, w)?;
                if !edit.caption_breaks.iter().any(|b| b.word == w) {
                    return Err(conflict(format!("no end or join is set after {w}")));
                }
                (w, None)
            }
            _ => {
                return Err(invalid(
                    "give one of --after <word id>, --join <caption id> or --clear <word id>",
                ))
            }
        };
        let op = Operation::SetCaptionBreak {
            word,
            kind: kind.map(String::from),
        };
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

fn one_word(p: &Project, id: &str) -> Result<String> {
    if id.contains(',') || id.contains("..") {
        return Err(invalid(format!("'{id}': give one word id, like m1.w12")));
    }
    Ok(transcript_words(p, id)?.remove(0))
}

/// Spell one word of a transcript another way, as the person or you heard it (a name or term the speech engine misheard): --word m1.w12 with --text, or --reset for what was heard. Captions and the transcript show the new spelling; the word keeps its time, so cutting it works as before. It's a change like any other (Undo takes it back), and it stays with the word if the clip is transcribed again. One word at a time; the text may hold a space ("Denko Cut"). For names that keep coming up, add them to `transcription --terms` before transcribing.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct WordText {
    /// Project folder.
    pub project: PathBuf,
    /// The word's id, from `transcript` (e.g. m1.w12).
    #[arg(long)]
    pub word: String,
    /// How to spell it.
    #[arg(long)]
    #[serde(default)]
    pub text: Option<String>,
    /// Spell it as it was heard again.
    #[arg(long)]
    #[serde(default)]
    pub reset: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for WordText {
    const NAME: &'static str = "word-text";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let text = match (&self.text, self.reset) {
            (Some(_), true) => return Err(invalid("give --text or --reset, not both")),
            (None, false) => return Err(invalid("give --text <spelling>, or --reset")),
            (Some(t), false) => {
                let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                if t.is_empty() {
                    return Err(invalid(
                        "--text is empty. To take a word out of the video, cut it with `cut --words`",
                    ));
                }
                if t.chars().count() > 100 {
                    return Err(invalid("--text is longer than 100 characters"));
                }
                Some(t)
            }
            (None, true) => None,
        };
        let mut p = Project::open(&self.project)?;
        let (media_id, index) = parse_word_id(&self.word)?;
        let edit = p.edit()?;
        let word = |t: Option<crate::model::Transcript>| {
            t.and_then(|t| t.words.into_iter().nth(index))
                .ok_or_else(|| {
                    not_found(format!(
                        "no word {} in the transcript. `transcript` lists the word ids",
                        self.word
                    ))
                })
        };
        let heard = word(p.heard(&media_id)?)?;
        let shown = word(p.transcript_with(&edit, &media_id)?)?;
        match &text {
            Some(t) if *t == shown.text.trim() => {
                return Err(conflict(format!("{} already reads \"{t}\"", self.word)));
            }
            None if shown.text == heard.text => {
                return Err(conflict(format!(
                    "{} already reads as it was heard",
                    self.word
                )));
            }
            _ => {}
        }
        let op = Operation::SetWordText {
            media_id,
            start: heard.start,
            was: shown.text.trim().to_string(),
            text,
        };
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// List proposals. Shows ones waiting for a decision unless --all is given.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Proposals {
    /// Project folder.
    pub project: PathBuf,
    /// Include applied, rejected and undone proposals.
    #[arg(long)]
    #[serde(default)]
    pub all: bool,
}

impl Command for Proposals {
    const NAME: &'static str = "proposals";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let p = Project::open(&self.project)?;
        let list: Vec<_> = p
            .proposals()?
            .into_iter()
            .filter(|x| self.all || x.status == ProposalStatus::Proposed)
            .collect();
        let edit = p.edit()?;
        Ok(json!({ "proposals": list, "planned_duration": render::snapped_duration(&p, &edit) }))
    }
}

fn decide_many(
    ctx: &Ctx,
    project: &Path,
    ids: &[String],
    all: bool,
    decision: Decision,
) -> Result<Value> {
    let _lock = Project::edit_lock(project)?;
    let p = Project::open(project)?;
    let mut skipped = Vec::new();
    let targets: Vec<String> = if all {
        let edit = p.edit()?;
        let verb = match decision {
            Decision::Apply => "apply",
            Decision::Reject => "reject",
            Decision::Undo => "undo",
        };
        let mut ids = Vec::new();
        let mut refused = None;
        for x in p.proposals()? {
            if x.status != ProposalStatus::Proposed {
                continue;
            }
            match crate::agents::check_decision(&p, &ctx.author, verb, &x.id, &x.operation, &edit) {
                Ok(()) => ids.push(x.id),
                Err(e) => {
                    refused = refused.or(Some(e));
                    skipped.push(x.id);
                }
            }
        }
        match refused {
            Some(e) if ids.is_empty() => return Err(e),
            _ => ids,
        }
    } else {
        ids.to_vec()
    };
    if targets.is_empty() {
        return Err(invalid(
            "no proposals given (pass ids, or --all for every pending proposal)",
        ));
    }
    let mut decided = Vec::new();
    let mut stale = Vec::new();
    for id in &targets {
        match p.decide(id, decision, &ctx.author) {
            Ok(()) => decided.push(id.clone()),
            // With --all, one worked out from an older edit stays pending
            // (applying an earlier one of the batch can be what moved it on).
            Err(e) if all && decision == Decision::Apply && e.code() == Code::Conflict => {
                stale.push(id.clone())
            }
            Err(e) => return Err(e),
        }
    }
    if decided.is_empty() && !stale.is_empty() {
        return Err(conflict(format!(
            "{} worked out from an older edit; propose them again from the edit as it is now",
            stale.join(", ")
        )));
    }
    let edit = p.edit()?;
    let mut out =
        json!({ "decided": decided, "planned_duration": render::snapped_duration(&p, &edit) });
    if !skipped.is_empty() {
        out["skipped"] = json!(skipped);
    }
    if !stale.is_empty() {
        out["stale"] = json!(stale);
    }
    Ok(out)
}

/// Apply proposals to the edit.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Apply {
    /// Project folder.
    pub project: PathBuf,
    /// Proposal ids, e.g. p1 p2.
    #[serde(default)]
    pub ids: Vec<String>,
    /// Apply every pending proposal.
    #[arg(long)]
    #[serde(default)]
    pub all: bool,
}

impl Command for Apply {
    const NAME: &'static str = "apply";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        decide_many(ctx, &self.project, &self.ids, self.all, Decision::Apply)
    }
}

/// Reject proposals. They stay in the history.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Reject {
    /// Project folder.
    pub project: PathBuf,
    /// Proposal ids, e.g. p3.
    #[serde(default)]
    pub ids: Vec<String>,
    /// Reject every pending proposal.
    #[arg(long)]
    #[serde(default)]
    pub all: bool,
}

impl Command for Reject {
    const NAME: &'static str = "reject";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        decide_many(ctx, &self.project, &self.ids, self.all, Decision::Reject)
    }
}

/// Undo applied proposals. Without ids, undoes the most recent change. Nothing is lost: they stay in the history and can be applied again (see redo).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Undo {
    /// Project folder.
    pub project: PathBuf,
    /// Proposal ids, e.g. p2. Leave out to undo the most recent change.
    #[serde(default)]
    pub ids: Vec<String>,
}

impl Command for Undo {
    const NAME: &'static str = "undo";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let ids = if self.ids.is_empty() {
            let p = Project::open(&self.project)?;
            vec![edit::undo_target(&p.events()?, &p.proposals()?)
                .ok_or_else(|| conflict("nothing to undo"))?]
        } else {
            self.ids
        };
        decide_many(ctx, &self.project, &ids, false, Decision::Undo)
    }
}

/// Apply again the change most recently undone.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Redo {
    /// Project folder.
    pub project: PathBuf,
}

impl Command for Redo {
    const NAME: &'static str = "redo";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let p = Project::open(&self.project)?;
        let id = edit::redo_target(&p.events()?, &p.proposals()?)
            .ok_or_else(|| conflict("nothing to redo"))?;
        decide_many(ctx, &self.project, &[id], false, Decision::Apply)
    }
}

/// Put a video, still image or sound on a timeline track. Pictures go on V2 or another video track above the main video (V1); a video on V1 joins the main sequence between clips. Sound goes on A2 or another audio track. It starts at an output time (--at seconds) or on a word (--word m1.w12) and stays with that moment when the edit changes. --track new adds a track. --move <id> moves something already placed.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Place {
    /// Project folder.
    pub project: PathBuf,
    /// The media to place, e.g. m4 (not needed with --move).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Track: v1 (the main video: a video joins it between clips, and one whose footage was all deleted comes back whole; while the main video is empty, a video on any video track becomes it), v2, v3, ... for pictures, a2, a3, ... for sound, or "new". Defaults to v2 for pictures and a2 for sound.
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// Where it starts, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or start on this word, e.g. m1.w12.
    #[arg(long)]
    #[serde(default)]
    pub word: Option<String>,
    /// How many seconds to use. Defaults to the whole file (4 s for a still).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub length: Option<f64>,
    /// Where to start inside the file, in seconds.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub from: Option<f64>,
    /// Volume change for sound, in dB. Defaults to -18, so music sits under speech.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub gain_db: Option<f64>,
    /// Move an item already placed (its id, e.g. p12) instead of placing a new one.
    #[arg(long = "move")]
    #[serde(default, rename = "move")]
    pub move_id: Option<String>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show where it would go without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Place {
    const NAME: &'static str = "place";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);

        let (op, what) = match &self.move_id {
            Some(id) => self.move_placed(&p, &edit, &segs, id)?,
            None => self.place_new(&p, &edit, &segs)?,
        };

        if self.dry_run {
            edit::check_unlocked(&edit, &op)?;
            let mut preview = edit.clone();
            edit::apply_operation(&mut preview, "preview", &op);
            let (shown, hidden) = layout::resolve(&preview, &render::segments(&p, &preview));
            let id = self.move_id.clone().unwrap_or_else(|| "preview".into());
            return Ok(json!({
                "dry_run": true,
                "operation": op,
                "placed": shown.iter().find(|r| r.placed.id == id),
                "hidden": hidden.iter().find(|h| h.id == id),
                "planned_duration": render::snapped_duration(&p, &preview),
            }));
        }

        let reason = self.reason.unwrap_or(what);
        let mut result = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        let id = self
            .move_id
            .clone()
            .or_else(|| result["proposal"]["id"].as_str().map(String::from));
        if let Some(id) = id {
            let edit = p.edit()?;
            let (shown, hidden) = layout::resolve(&edit, &render::segments(&p, &edit));
            let mine = shown.iter().find(|r| r.placed.id == id);
            if let Some(r) = mine {
                let plays = r.out_end - r.out_start;
                if plays < r.placed.length - 0.05 {
                    result["shortened_to"] = json!(round3(plays));
                }
            }
            result["placed"] = json!(mine);
            result["hidden"] = json!(hidden.iter().find(|h| h.id == id));
        }
        Ok(result)
    }
}

impl Place {
    fn move_placed(
        &self,
        p: &Project,
        edit: &Edit,
        segs: &[TimelineSegment],
        id: &str,
    ) -> Result<(Operation, String)> {
        let item = edit
            .placed
            .iter()
            .find(|x| x.id == id)
            .ok_or_else(|| not_found(format!("nothing placed has the id {id}")))?;
        // A graphic moves like a still.
        let kind = crate::graphics::item_kind(p, item)?;
        let name = crate::graphics::item_name(p, item)?;
        let requested = self.track.clone().unwrap_or_else(|| item.track.clone());
        if requested == "v1" {
            return Err(invalid("placed items stay above or below the main video; to use this video in the main video, place its media on V1"));
        }
        let (track, new_track) = target_track(edit, &requested, kind)?;
        let at = if self.at.is_some() || self.word.is_some() {
            anchor_for(p, segs, &self.word, self.at)?
        } else {
            item.at.clone()
        };
        let what = format!("Moved {name} to {}", track.to_uppercase());
        Ok((
            Operation::MovePlaced {
                id: id.to_string(),
                track,
                new_track,
                at,
            },
            what,
        ))
    }

    fn place_new(
        &self,
        p: &Project,
        edit: &Edit,
        segs: &[TimelineSegment],
    ) -> Result<(Operation, String)> {
        let media_id = self.media.clone().ok_or_else(|| {
            invalid("give --media (the media to place) or --move (an item to move)")
        })?;
        let media = p.media(&media_id)?.clone();
        let default_track = if media.kind == MediaKind::Audio {
            "a2"
        } else {
            "v2"
        };
        let mut requested = self
            .track
            .clone()
            .unwrap_or_else(|| default_track.to_string());
        // With nothing in the main video yet, a video put on any video track
        // becomes the main video: everything else is timed against it.
        let first_video = segs.is_empty()
            && media.kind == MediaKind::Video
            && (requested == "new" || requested.starts_with('v'));
        if first_video {
            requested = "v1".to_string();
        }
        if requested == "v1" {
            self.place_on_main(p, edit, segs, media_id, &media, first_video)
        } else {
            self.place_on_track(p, edit, segs, media_id, &media, &requested)
        }
    }

    fn place_on_main(
        &self,
        p: &Project,
        edit: &Edit,
        segs: &[TimelineSegment],
        media_id: String,
        media: &MediaItem,
        first_video: bool,
    ) -> Result<(Operation, String)> {
        if media.kind != MediaKind::Video {
            return Err(invalid(format!(
                "V1 can't take {}: stills go on a track above the main video (V2 or a new one), sound on an audio track.",
                media.kind.name()
            )));
        }
        let at = if self.word.is_some() {
            let anchor = anchor_for(p, segs, &self.word, None)?;
            layout::out_time(segs, &anchor).ok()
        } else {
            if self.at.is_some() && !segs.is_empty() {
                anchor_for(p, segs, &None, self.at)?;
            }
            self.at
        };
        let before = sequence_slot(edit, segs, &media_id, at);
        let already = segs.iter().any(|s| s.media_id == media_id);
        let what = if first_video {
            format!("Made {} the main video", file_name(&media.path))
        } else if already {
            format!("Moved {} in the main video", file_name(&media.path))
        } else {
            format!("Put {} in the main video", file_name(&media.path))
        };
        let place = Operation::PlaceInSequence {
            media_id: media_id.clone(),
            before,
        };
        // A clip whose footage was all deleted would come back empty, so
        // placing it again brings it back whole.
        let Some(clip) = edit.clips.iter().find(|c| c.media_id == media_id) else {
            return Ok((place, what));
        };
        let removed: Vec<(f64, f64)> = edit
            .removed
            .iter()
            .filter(|r| r.media_id == media_id)
            .map(|r| (r.start, r.end))
            .collect();
        let kept: f64 = edit::subtract(&[(clip.start, clip.end)], &removed)
            .iter()
            .map(|(a, b)| b - a)
            .sum();
        if removed.is_empty() || kept >= edit::MIN_SEGMENT {
            return Ok((place, what));
        }
        let restore = Operation::RestoreRanges {
            ranges: vec![TimeRange {
                media_id,
                start: clip.start,
                end: clip.end,
            }],
        };
        let steps = Operation::Steps {
            label: what.clone(),
            steps: vec![restore, place],
        };
        Ok((steps, what))
    }

    fn place_on_track(
        &self,
        p: &Project,
        edit: &Edit,
        segs: &[TimelineSegment],
        media_id: String,
        media: &MediaItem,
        requested: &str,
    ) -> Result<(Operation, String)> {
        let (track, new_track) = target_track(edit, requested, media.kind)?;
        let mut at = anchor_for(p, segs, &self.word, self.at)?;
        // A video that's also in the main sequence comes out of it, unless it's
        // all the main video has.
        let leave_out_of_main = media.kind == MediaKind::Video
            && edit
                .clips
                .iter()
                .any(|c| c.enabled && c.media_id == media_id)
            && edit
                .clips
                .iter()
                .any(|c| c.enabled && c.media_id != media_id);
        let mut reanchor = Vec::new();
        if leave_out_of_main && self.word.is_none() {
            // Time the drop against the main video as it will be once
            // this clip has left it, so it lands where it was dropped.
            if let Some(t) = self.at {
                let mut after = edit.clone();
                if let Some(c) = after.clips.iter_mut().find(|c| c.media_id == media_id) {
                    c.enabled = false;
                }
                let segs_after = render::segments(p, &after);
                let end = segs_after.last().map(|s| s.out_end).unwrap_or(0.0);
                if let Some(found) = layout::source_at(&segs_after, t.min((end - 0.05).max(0.0))) {
                    at = found;
                }
            }
        }
        if leave_out_of_main {
            if let Some(outside) = moment_outside(segs, &media_id) {
                if at.media_id == media_id {
                    at = outside.clone();
                }
                reanchor = edit
                    .placed
                    .iter()
                    .filter(|x| x.at.media_id == media_id)
                    .map(|x| Reanchor {
                        id: x.id.clone(),
                        at: outside.clone(),
                    })
                    .collect();
            }
        }
        let src_in = self.from.unwrap_or(0.0).max(0.0);
        let available = if media.kind == MediaKind::Image {
            f64::MAX
        } else {
            (media.info.duration - src_in).max(0.0)
        };
        if available <= 0.04 {
            return Err(invalid(format!(
                "{} is only {:.1} s long",
                file_name(&media.path),
                media.info.duration
            )));
        }
        if let Some(l) = self.length {
            if !l.is_finite() || l <= 0.0 {
                return Err(invalid("--length must be more than 0 seconds"));
            }
        }
        if self.from.is_some_and(|f| !f.is_finite() || f < 0.0) {
            return Err(invalid("--from must be 0 seconds or more"));
        }
        let wanted = self.length.unwrap_or(if media.kind == MediaKind::Image {
            4.0
        } else {
            available
        });
        let length = round3(wanted.min(available).max(0.1));
        let gain_db = match media.kind {
            MediaKind::Audio => self.gain_db.unwrap_or(-18.0),
            _ => 0.0,
        };
        let what = format!(
            "Placed {} on {}",
            file_name(&media.path),
            track.to_uppercase()
        );
        Ok((
            Operation::Place {
                track,
                new_track,
                media_id,
                at,
                src_in: round3(src_in),
                length,
                gain_db,
                leave_out_of_main,
                reanchor,
            },
            what,
        ))
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

/// Take something placed (a clip, still or sound) off its track. Use the id the timeline shows for it.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Unplace {
    /// Project folder.
    pub project: PathBuf,
    /// The placed item's id, e.g. p12 (`--id` works too).
    #[arg(long, alias = "id")]
    #[serde(alias = "id")]
    pub item: String,
    /// Also move the items after it on its track up by its length.
    #[arg(long)]
    #[serde(default)]
    pub close_gap: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Unplace {
    const NAME: &'static str = "unplace";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let item = edit
            .placed
            .iter()
            .find(|x| x.id == self.item)
            .ok_or_else(|| not_found(format!("nothing placed has the id {}", self.item)))?;
        let name = crate::graphics::item_name(&p, item)?;
        let reason = self.reason.clone().unwrap_or_else(|| {
            let gap = if self.close_gap {
                " and closed the gap"
            } else {
                ""
            };
            format!("Took {name} off {}{gap}", item.track.to_uppercase())
        });
        let op = if self.close_gap {
            let segs = render::segments(&p, &edit);
            let r = placed_now(&edit, &segs, &self.item)?;
            let mut steps = vec![Operation::Unplace {
                id: self.item.clone(),
            }];
            steps.extend(shift_after(
                &edit,
                &segs,
                &r.placed.track,
                &self.item,
                r.out_end,
                -(r.out_end - r.out_start),
            ));
            as_one("Delete and close the gap", steps)
        } else {
            Operation::Unplace { id: self.item }
        };
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Add, remove, hide, mute or lock a timeline track. "add" needs --kind video or audio; "remove" and "set" need --id (e.g. v2, a3). V1, Captions and A1 belong to the main video and can't be removed.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct TrackCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "add", "remove" or "set".
    #[arg(value_enum)]
    pub action: TrackAction,
    /// For add: "video" or "audio".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub kind: Option<NewTrackKind>,
    /// The track, e.g. v2 or a3.
    #[arg(long)]
    #[serde(default)]
    pub id: Option<String>,
    /// Hide a video track (true) or show it (false).
    #[arg(long)]
    #[serde(default)]
    pub hidden: Option<bool>,
    /// Mute an audio track (true) or unmute it (false).
    #[arg(long)]
    #[serde(default)]
    pub muted: Option<bool>,
    /// Lock a track against changes (true) or unlock it (false).
    #[arg(long)]
    #[serde(default)]
    pub locked: Option<bool>,
    /// Remove a track even if things are placed on it (they come off with it).
    #[arg(long)]
    #[serde(default)]
    pub with_items: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for TrackCmd {
    const NAME: &'static str = "track";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let find = |id: &Option<String>| -> Result<Track> {
            let id = id
                .as_deref()
                .ok_or_else(|| invalid("give --id, e.g. --id v2"))?;
            edit.tracks
                .iter()
                .find(|t| t.id == id)
                .cloned()
                .ok_or_else(|| not_found(format!("there's no track {}", id.to_uppercase())))
        };
        let op = match self.action {
            TrackAction::Add => {
                let kind = match self.kind {
                    Some(NewTrackKind::Video) => TrackKind::Video,
                    Some(NewTrackKind::Audio) => TrackKind::Audio,
                    None => return Err(invalid("give --kind video or --kind audio")),
                };
                Operation::AddTrack {
                    id: edit::next_track_id(&edit, kind),
                }
            }
            TrackAction::Remove => {
                let track = find(&self.id)?;
                if track.is_main() {
                    return Err(invalid(format!(
                        "{} belongs to the main video and can't be removed",
                        track.id.to_uppercase()
                    )));
                }
                let items = edit.placed.iter().filter(|x| x.track == track.id).count();
                if items > 0 && !self.with_items {
                    return Err(conflict(format!(
                        "{} has {items} item(s) on it; add --with-items to remove them with it",
                        track.id.to_uppercase()
                    )));
                }
                Operation::RemoveTrack { id: track.id }
            }
            TrackAction::Set => {
                let track = find(&self.id)?;
                if self.hidden.is_some() && track.kind != TrackKind::Video {
                    return Err(invalid(
                        "only video tracks can be hidden; mute an audio track instead",
                    ));
                }
                if self.muted.is_some() && track.kind != TrackKind::Audio {
                    return Err(invalid(
                        "only audio tracks can be muted; hide a video track instead",
                    ));
                }
                if self.hidden.is_none() && self.muted.is_none() && self.locked.is_none() {
                    return Err(invalid(
                        "nothing to change: give --hidden, --muted or --locked",
                    ));
                }
                Operation::SetTrack {
                    id: track.id,
                    hidden: self.hidden,
                    muted: self.muted,
                    locked: self.locked,
                }
            }
        };
        let (summary, _) = edit::summarize(&op);
        let reason = self.reason.unwrap_or(summary);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Render a fast, half-resolution preview of the current edit (16x9 or 9x16). After the first, only the stretches a change touched are rendered again.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Render {
    /// Project folder.
    pub project: PathBuf,
    /// "16x9" or "9x16".
    #[arg(long, default_value = "16x9")]
    #[serde(default = "d_target")]
    pub target: String,
    /// "burn", "srt", "both" or "none".
    #[arg(long, value_enum, default_value_t = CaptionsMode::Burn)]
    #[serde(default = "d_burn")]
    pub captions: CaptionsMode,
    /// Output file (defaults to .denkocut/renders/preview-<target>.mp4).
    #[arg(long)]
    #[serde(default)]
    pub out: Option<PathBuf>,
    /// Show the FFmpeg command without running it.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
    /// Leave out graphics that aren't drawn yet (with a warning) instead of drawing them first.
    #[arg(long)]
    #[serde(default)]
    pub skip_graphics: bool,
}

impl Command for Render {
    const NAME: &'static str = "render";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let opts = RenderOptions {
            target: self.target,
            final_quality: false,
            high_quality: false,
            captions: self.captions,
            output: self.out,
            output_dir: None,
            dry_run: self.dry_run,
        };
        let progress = |m: &str| ctx.say(m);
        let report = render::render_skip(&ctx.tools, &p, &opts, self.skip_graphics, &progress)?;
        let failed: Vec<_> = report.plan_checks.iter().filter(|c| !c.passed).collect();
        let mut out = serde_json::to_value(&report)?;
        out["checks"] = serde_json::to_value(failed)?;
        Ok(out)
    }
}

/// Export the final, full-resolution video into the exports folder, then run the quality checks on it. Either one --target (16x9 or 9x16, with --quality and --captions), or one or more --preset (see `presets`) with --set overrides, --name and --hardware.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Export {
    /// Project folder.
    pub project: PathBuf,
    /// "16x9" (the default) or "9x16". Not with --preset.
    #[arg(long)]
    #[serde(default)]
    pub target: Option<String>,
    /// "burn", "srt", "both" (the default) or "none". Not with --preset (use --set <preset>.captions=...).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub captions: Option<CaptionsMode>,
    /// "standard" (the default: good for posting anywhere) or "high" (slower, larger files that hold up to re-editing). Not with --preset (use --set <preset>.quality=...).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub quality: Option<Quality>,
    /// Output file (defaults to exports/<name>-<target>.mp4). Not with --preset.
    #[arg(long)]
    #[serde(default)]
    pub out: Option<PathBuf>,
    /// Folder to save into, keeping the usual file names (ignored when --out is given).
    #[arg(long)]
    #[serde(default)]
    pub out_dir: Option<PathBuf>,
    /// Presets to export, by id (repeat it, or separate ids with commas): youtube, vertical (also shorts, reels or tiktok), youtube-4k, square (1080x1080, for the LinkedIn and X feeds), instagram-feed, master, audio-mp3, audio-wav, custom (any width × height, cropped to fill).
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub preset: Vec<String>,
    /// Change one preset's setting: <preset>.<key>=<value> (repeatable). Keys: format (mp4, mov, mp3, wav), codec (h264, h265, prores), width, height, fps (24, 25, 30, 50, 60 or source), quality (high, balanced, small), captions (burn, srt, both, none), audio_bitrate (e.g. 192k), sample_rate (48000 or 44100), channels (2, or 1 for mono).
    #[arg(long)]
    #[serde(default)]
    pub set: Vec<String>,
    /// Base file name for presets: files are <name>-<preset>.<ext> (defaults to the project's name).
    #[arg(long)]
    #[serde(default)]
    pub name: Option<String>,
    /// Encode H.264 and H.265 on the graphics card when this computer can (NVIDIA, Intel, AMD or Apple), else in software with a warning. Only with --preset.
    #[arg(long)]
    #[serde(default)]
    pub hardware: bool,
    /// Show what would be made, its size and the FFmpeg command, without making anything (with presets: each file's `path`, `estimated_bytes` and `ffmpeg_args`).
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
    /// Leave out graphics that aren't drawn yet (with a warning) instead of drawing them first.
    #[arg(long)]
    #[serde(default)]
    pub skip_graphics: bool,
}

impl Command for Export {
    const NAME: &'static str = "export";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        if !self.preset.is_empty() {
            return self.export_presets(ctx);
        }
        for (given, flag) in [
            (!self.set.is_empty(), "--set"),
            (self.name.is_some(), "--name"),
            (self.hardware, "--hardware"),
        ] {
            if given {
                return Err(invalid(format!("{flag} works with --preset")));
            }
        }
        let high_quality = self.quality == Some(Quality::High);
        let p = Project::open(&self.project)?;
        let opts = RenderOptions {
            target: self.target.unwrap_or_else(d_target),
            final_quality: true,
            high_quality,
            captions: self.captions.unwrap_or(CaptionsMode::Both),
            output: self.out,
            output_dir: self.out_dir,
            dry_run: self.dry_run,
        };
        let progress = |m: &str| ctx.say(m);
        let report = render::render_skip(&ctx.tools, &p, &opts, self.skip_graphics, &progress)?;
        if report.dry_run {
            return Ok(json!({ "render": report }));
        }
        ctx.say("Running quality checks ...");
        let mut checks = check::check(
            &ctx.tools,
            &PathBuf::from(&report.output),
            Some(report.planned_duration),
            Some(report.fps),
            report.segments,
            &report.still_windows,
            &report.black_windows,
            &progress,
        )?;
        checks.add(report.plan_checks.clone());
        Ok(json!({ "render": report, "checks": checks }))
    }
}

impl Export {
    fn export_presets(self, ctx: &Ctx) -> Result<Value> {
        for (given, flag) in [
            (self.target.is_some(), "--target"),
            (
                self.quality.is_some(),
                "--quality (use --set <preset>.quality=...)",
            ),
            (
                self.captions.is_some(),
                "--captions (use --set <preset>.captions=...)",
            ),
            (self.out.is_some(), "--out (use --name and --out-dir)"),
        ] {
            if given {
                return Err(invalid(format!("{flag} doesn't go with --preset")));
            }
        }
        let p = Project::open(&self.project)?;
        let mut chosen: Vec<presets::Preset> = Vec::new();
        // JSON callers can separate ids with commas too, as on the command line.
        let ids = self.preset.iter().flat_map(|s| s.split(',')).map(str::trim);
        for id in ids.filter(|id| !id.is_empty()) {
            if chosen.iter().any(|c| c.id == presets::canonical(id)) {
                return Err(invalid(format!("preset {id} is listed twice")));
            }
            chosen.push(presets::find(&p, id)?);
        }
        if chosen.is_empty() {
            return Err(invalid(
                "--preset needs a preset id, e.g. --preset vertical",
            ));
        }
        presets::apply_overrides(&mut chosen, &self.set)?;
        let encoders = presets::encoders(&ctx.tools)?;
        let name = render::sanitize(self.name.as_deref().unwrap_or(&p.file.name));
        let folder = self.out_dir.clone().unwrap_or_else(|| p.exports_dir());
        let source_fps = render::choose_fps(&p, &p.edit()?);

        // Every file is planned, and every problem found, before any is made.
        let mut warnings: Vec<String> = Vec::new();
        let mut jobs = Vec::new();
        for preset in &chosen {
            let hardware = match preset.codec.as_deref() {
                Some(codec @ ("h264" | "h265")) if self.hardware => {
                    let found = presets::hardware_encoder(&ctx.tools, codec)?;
                    if found.is_none() {
                        warnings.push(format!(
                            "No hardware {} encoder works on this computer, so {} is encoded in software.",
                            if codec == "h264" { "H.264" } else { "H.265" },
                            preset.id
                        ));
                    }
                    found
                }
                _ => None,
            };
            if hardware.is_none() {
                presets::require_encoder(preset, &encoders)?;
            }
            let fps = preset.fps.unwrap_or(source_fps);
            let encoding = presets::encoding(preset, fps, hardware)?;
            let fit = match p.target(&preset.aspect) {
                Ok(t) => t.fit.clone(),
                Err(_) => "fill".to_string(),
            };
            let captions = match preset.captions.as_str() {
                "burn" => CaptionsMode::Burn,
                "srt" => CaptionsMode::Srt,
                "both" => CaptionsMode::Both,
                _ => CaptionsMode::None,
            };
            let job = render::Job {
                work_name: format!("{}-export", preset.id),
                target: preset.id.clone(),
                quality: preset.quality.clone(),
                width: preset.width.unwrap_or(0),
                height: preset.height.unwrap_or(0),
                fit,
                fps: preset.fps,
                audio_only: preset.is_audio(),
                sound: render::Sound {
                    sample_rate: preset.sample_rate,
                    channels: preset.channels,
                },
                captions,
                encode: encoding.args.clone(),
                output: folder.join(format!("{name}-{}.{}", preset.id, preset.extension())),
                dry_run: true,
                skip_graphics: self.skip_graphics,
                in_stretches: false,
            };
            let plan = render::render_job(&ctx.tools, &p, &job, &|_| {})?;
            jobs.push((preset, job, encoding, plan));
        }

        if self.dry_run {
            let files: Vec<Value> = jobs
                .iter()
                .map(|(preset, _, encoding, plan)| {
                    json!({
                        "preset": preset.id,
                        "path": plan.output,
                        "srt": plan.srt,
                        "encoder": encoding.encoder,
                        "estimated_bytes": (encoding.bytes_per_second * plan.planned_duration).round() as u64,
                        "ffmpeg_args": plan.ffmpeg_args,
                    })
                })
                .collect();
            return Ok(json!({ "dry_run": true, "files": files, "warnings": warnings }));
        }

        let mut files = Vec::new();
        let mut reports = Vec::new();
        let mut passed = true;
        for (k, (preset, mut job, encoding, _)) in jobs.into_iter().enumerate() {
            ctx.say(&format!(
                "Exporting {} ({} of {}) ...",
                preset.label,
                k + 1,
                chosen.len()
            ));
            job.dry_run = false;
            let progress = |m: &str| ctx.say(m);
            let report = render::render_job(&ctx.tools, &p, &job, &progress)?;
            warnings.extend(report.warnings.iter().cloned());
            ctx.say("Running quality checks ...");
            let expected = (!job.audio_only).then_some(report.planned_duration);
            let mut checks = check::check(
                &ctx.tools,
                &job.output,
                expected,
                (!job.audio_only).then_some(report.fps),
                report.segments,
                &report.still_windows,
                &report.black_windows,
                &progress,
            )?;
            checks.add(report.plan_checks.clone());
            passed &= checks.passed;
            let size_bytes = std::fs::metadata(&job.output).map(|m| m.len()).ok();
            files.push(json!({
                "preset": preset.id,
                "path": report.output,
                "size_bytes": size_bytes,
                "duration": checks.duration,
                "srt": report.srt,
                "encoder": encoding.encoder,
                "passed": checks.passed,
            }));
            let mut report_json = serde_json::to_value(&checks)?;
            report_json["preset"] = json!(preset.id);
            reports.push(report_json);
        }
        Ok(json!({
            "files": files,
            "checks": { "passed": passed, "files": reports },
            "warnings": warnings,
        }))
    }
}

/// The export presets (YouTube, Shorts, Reels, TikTok, Instagram feed, a ProRes master, MP3 and WAV sound) with their size, format, codec, quality and captions, and which encoders this computer's FFmpeg has. Read-only. `result.presets[]`: {id, label, spec, width, height (null for sound), aspect (16x9, 9x16, 1x1, 4x5, audio, custom), format, codec, fps (null keeps the footage's), quality, captions, audio_bitrate, sample_rate, channels, default}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct PresetsCmd {
    /// Project folder.
    pub project: PathBuf,
}

impl Command for PresetsCmd {
    const NAME: &'static str = "presets";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let list = presets::list(&p);
        let mut warnings = Vec::new();
        let encoders = match presets::encoders(&ctx.tools) {
            Ok(e) => {
                warnings.extend(presets::missing_encoders(&list, &e));
                e
            }
            Err(e) => {
                warnings.push(format!("Couldn't list FFmpeg's encoders: {e}"));
                presets::Encoders::default()
            }
        };
        Ok(json!({ "presets": list, "encoders": encoders, "warnings": warnings }))
    }
}

/// Run the quality checks on a rendered file: duration, loudness, true peak, black frames and frozen video. With --project, the duration is compared with the current edit.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Check {
    /// The video file to check.
    pub file: PathBuf,
    /// Project folder, to compare the duration with the current edit.
    #[arg(long)]
    #[serde(default)]
    pub project: Option<PathBuf>,
}

impl Command for Check {
    const NAME: &'static str = "check";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let (expected, segments) = match &self.project {
            Some(path) => {
                let p = Project::open(path)?;
                let edit = p.edit()?;
                (
                    Some(render::snapped_duration(&p, &edit)),
                    render::segments(&p, &edit).len(),
                )
            }
            None => (None, 0),
        };
        let progress = |m: &str| ctx.say(m);
        Ok(serde_json::to_value(check::check(
            &ctx.tools,
            &self.file,
            expected,
            None,
            segments,
            &[],
            &[],
            &progress,
        )?)?)
    }
}

/// The current edit on the output timeline: kept segments with their audio levels, the cut points and which proposals made them, and the caption timings. Use it to draw tracks or to find where a moment lands in the video.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct TimelineView {
    /// Project folder.
    pub project: PathBuf,
    /// "16x9", "9x16", "1x1" or "4x5": the frame it's shown in. Captions are grouped differently for each, and 1x1 and 4x5 are cropped to fill, as their exports are.
    #[arg(long, default_value = "16x9")]
    #[serde(default = "d_target")]
    pub target: String,
}

impl Command for TimelineView {
    const NAME: &'static str = "timeline";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        views::timeline_json(ctx, &Project::open(&self.project)?, &self.target)
    }
}

/// Listens to a song (or any sound) so you can edit to it: its tempo (BPM, null without a steady beat) and `tempo_confidence` (0 to 1), every beat, the first beat of each bar (`downbeats`, a guess assuming 4 beats a bar), how loud (`energy`) and how busy (`activity`) it is over time (0 to 100, `energy_per_second` values a second), its `sections` (each with `intensity` 0 to 100 and `level` quiet, medium or full), `rises` and `drops` between sections, and `takes_off`: where it first rises into its full sound, or null. Times are seconds of the file. With `--item`, `on_timeline` gives the same in seconds of the timeline for the part of the song that item uses. Runs on this computer; cached until the file changes.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct MusicCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The song or other sound (a media id such as m5); a video's sound works too (anything without sound is `invalid_input`).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// A placed sound (its id, e.g. p12): analyses its file and adds `on_timeline`.
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
}

impl Command for MusicCmd {
    const NAME: &'static str = "music";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let placed = match &self.item {
            Some(id) => {
                let edit = p.edit()?;
                let segs = render::segments(&p, &edit);
                Some(crate::timeline_ops::placed_now(&edit, &segs, id)?)
            }
            None => None,
        };
        let media = match (&self.media, &placed) {
            (Some(m), None) => m.clone(),
            (None, Some(r)) => r.placed.media_id.clone(),
            (Some(m), Some(r)) if *m == r.placed.media_id => m.clone(),
            _ => {
                return Err(invalid(
                    "give --media (a sound in the project) or --item (a placed sound)",
                ))
            }
        };
        let progress = |m: &str| ctx.say(m);
        let music = crate::music::ensure(&ctx.tools, &p, &media, &progress)?;
        let mut out = serde_json::to_value(&music)?;
        if let Some(obj) = out.as_object_mut() {
            obj.remove("recipe");
            obj.insert("media".into(), json!(media));
        }
        if let Some(r) = &placed {
            out["on_timeline"] = crate::music::on_timeline(&music, r);
        }
        Ok(out)
    }
}

/// A small picture of a video or still, for a thumbnail: a frame a tenth of the way into a video (at most 2 s), or the still itself, at most 240 px on its long side. Made on this computer and kept in .denkocut/cache/posters/; made again only when the file changes. `result.path` is the JPEG. A sound file has none (invalid_input).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct PosterCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The video or still (a media id such as m1).
    #[arg(long)]
    pub media: String,
}

impl Command for PosterCmd {
    const NAME: &'static str = "poster";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let path = crate::posters::poster(&ctx.tools, &p, &self.media)?;
        Ok(json!({ "path": path.display().to_string() }))
    }
}

/// Make small preview copies (540p, quick to seek) of the project's videos, for live playback in the desktop app. Copies already made are kept; --force remakes them. Exports always use the original files.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ProxyCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Only this clip (e.g. m2).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Make them again even if they exist.
    #[arg(long)]
    #[serde(default)]
    pub force: bool,
    /// Show what would be made without making anything (each copy it would make has `would_make: true`).
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ProxyCmd {
    const NAME: &'static str = "proxy";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let progress = |m: &str| ctx.say(m);
        let media = crate::proxy::ensure(
            &ctx.tools,
            &p,
            self.media.as_deref(),
            self.force,
            self.dry_run,
            &progress,
        )?;
        Ok(json!({ "media": media, "dry_run": self.dry_run }))
    }
}

/// Colour-grade a piece of the main video (--at, any time inside it), every piece of a clip (--media), or a placed picture (--item). Repeat them (or give lists in JSON) to grade several in one change that one undo takes back. Values left out keep theirs. The grade runs in this order: noise reduction (--denoise); the footage decoded to linear light (--color-space, or a camera LUT); exposure and white balance there; the roll into Rec. 709; basic correction, colour wheels, curves, HSL (keyed on the colours as shot); your creative LUT (--lut); the look (--look-strength of it); skin changes (--skin) and protection; density, fade, then --intensity of the whole and the highlight roll-off; clarity, vignette, sharpening and grain come after. --face-exposure and --background-exposure add stops inside and outside a soft shape around the piece's main face (from `faces`), as part of the exposure step. `lut` gives the same grade as a .cube file for the live preview, and the export uses that very file.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct GradeCmd {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside a main-video piece, in seconds of the finished video. Not a freeze frame. Repeatable (a list in JSON).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default, deserialize_with = "one_or_many")]
    #[schemars(schema_with = "number_or_list")]
    pub at: Vec<f64>,
    /// A placed picture to grade (its id, e.g. p12). `not_found` when unknown. Repeatable (a list in JSON).
    #[arg(long)]
    #[serde(default, deserialize_with = "one_or_many")]
    #[schemars(schema_with = "string_or_list")]
    pub item: Vec<String>,
    /// A clip to grade every piece of (e.g. m2). `not_found` when it isn't in the main video. Repeatable (a list in JSON).
    #[arg(long)]
    #[serde(default, deserialize_with = "one_or_many")]
    #[schemars(schema_with = "string_or_list")]
    pub media: Vec<String>,
    /// Or every clip on a track, on its own: v1 or a1 (every clip of the main video, whole) or another track's id (every picture on it).
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// A look on top of the correction: natural, warm, cool, punchy, muted, film or none. A look keeps black and white where they are and never clips; warm and cool turn only the midtones.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub look: Option<crate::grade_ops::LookChoice>,
    /// How much of the look, 0 to 100 (default 100).
    #[arg(long)]
    #[serde(default)]
    pub look_strength: Option<f64>,
    /// Exposure in stops, -4 to 4 (1 doubles the light).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub exposure: Option<f64>,
    /// -100 to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub contrast: Option<f64>,
    /// -100 (black and white) to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub saturation: Option<f64>,
    /// -100 (cooler, bluer) to 100 (warmer, more orange).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub temperature: Option<f64>,
    /// -100 (greener) to 100 (more magenta).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub tint: Option<f64>,
    /// -100 to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub highlights: Option<f64>,
    /// -100 to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub shadows: Option<f64>,
    /// -100 to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub whites: Option<f64>,
    /// -100 to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub blacks: Option<f64>,
    /// Saturation that spares colours already strong, -100 to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub vibrance: Option<f64>,
    /// A colour wheel, as <shadows|midtones|highlights>:<x>,<y>,<l> (x towards blue, y towards red, l brightness; -1 to 1 each). Repeat for several wheels.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub wheel: Vec<String>,
    /// A curve, as <luma|red|green|blue>:<in>/<out>,<in>/<out>,... (0 to 100; 0/0 and 100/100 are implied; rising between points; "red:" makes it straight again). Repeat for several curves.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub curve: Vec<String>,
    /// One colour range, as <reds|oranges|yellows|greens|cyans|blues|purples|magentas>:<hue>,<saturation>,<luminance> (hue -30 to 30 degrees, the others -100 to 100). Repeat for several ranges.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub hsl: Vec<String>,
    /// Keep skin tones out of colour changes: saturation, vibrance, temperature, tint, HSL, colour curves and wheels, the LUT and the look's colour; brightness and contrast still apply (true or false).
    #[arg(long)]
    #[serde(default)]
    pub skin_protect: Option<bool>,
    /// Change skin tones alone, as <exposure>,<saturation>,<hue> (stops -2 to 2; -100 to 100; degrees -30, redder, to 30, more yellow). "0,0,0" takes it off.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub skin: Option<String>,
    /// Strong colours darker as well as richer, as film does, 0 to 100.
    #[arg(long)]
    #[serde(default)]
    pub density: Option<f64>,
    /// Highlights ease into white instead of clipping (true or false).
    #[arg(long)]
    #[serde(default)]
    pub rolloff: Option<bool>,
    /// Noise reduction, 0 to 100 (for dim webcam and phone footage; about 30 is plenty). Runs first.
    #[arg(long)]
    #[serde(default)]
    pub denoise: Option<f64>,
    /// Local contrast: more detail in midtones without harder edges, 0 to 100.
    #[arg(long)]
    #[serde(default)]
    pub clarity: Option<f64>,
    /// Stops added to the speaker's face alone, inside a soft shape around the piece's main face, -2 to 2 (about 0.2 to 0.4 lifts a face a little under its band). Needs `faces`; does nothing in a piece where no face was found.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub face_exposure: Option<f64>,
    /// Stops added to everything around the face, -2 to 2 (negative quiets a bright window or lamp behind the speaker). Needs `faces`; does nothing in a piece where no face was found.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub background_exposure: Option<f64>,
    /// Darker edges with the middle left alone, as <amount>,<feather>,<roundness> (0 to 100 each; feather and roundness 50 when left out; amount 0 is off). Only when the person asks for it: a colour grade changes colour.
    #[arg(long)]
    #[serde(default)]
    pub vignette: Option<String>,
    /// 0 to 100.
    #[arg(long)]
    #[serde(default)]
    pub sharpen: Option<f64>,
    /// Film grain, 0 to 100.
    #[arg(long)]
    #[serde(default)]
    pub grain: Option<f64>,
    /// Lifted blacks, 0 to 100.
    #[arg(long)]
    #[serde(default)]
    pub fade: Option<f64>,
    /// How the footage was recorded: rec709, slog3 (Sony S-Log3, S-Gamut3.Cine), vlog (Panasonic), clog3 (Canon Log 3, Cinema Gamut), logc3 (ARRI, EI 800), flog (Fujifilm), hlg or pq (HDR, tone-mapped to SDR).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub color_space: Option<crate::grade_ops::ColorSpaceChoice>,
    /// A .cube LUT (used where it is, never copied), or "none" to take it off. `invalid_input` when it's missing or not a .cube. See --lut-input for what it's made for.
    #[arg(long)]
    #[serde(default)]
    pub lut: Option<String>,
    /// What the LUT is made for: rec709 (a creative LUT for normal pictures, the default; it runs after correction) or camera (a camera maker's LUT for log or HDR footage as recorded: it takes the place of the colour space transform, and set --color-space to the footage's so exposure and white balance still work in its light).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub lut_input: Option<crate::grade_ops::LutInputChoice>,
    /// Strength of the whole grade, corrections included, 0 to 100 (default 100).
    #[arg(long)]
    #[serde(default)]
    pub intensity: Option<f64>,
    /// Copy the grade of the piece playing at this time (seconds of the finished video); values given as well go on top.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub copy_from_at: Option<f64>,
    /// Copy the grade of this placed picture; values given as well go on top.
    #[arg(long)]
    #[serde(default)]
    pub copy_from_item: Option<String>,
    /// Put the whole grade back to as shot first.
    #[arg(long)]
    #[serde(default)]
    pub reset: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for GradeCmd {
    const NAME: &'static str = "grade";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let places = crate::grade_ops::places(
            &p,
            &edit,
            &segs,
            (&self.at, &self.item, &self.media),
            &self.track,
        )?;
        let ask = crate::grade_ops::GradeAsk {
            look: self.look,
            look_strength: self.look_strength,
            exposure: self.exposure,
            contrast: self.contrast,
            saturation: self.saturation,
            temperature: self.temperature,
            tint: self.tint,
            highlights: self.highlights,
            shadows: self.shadows,
            whites: self.whites,
            blacks: self.blacks,
            vibrance: self.vibrance,
            wheel: self.wheel,
            curve: self.curve,
            hsl: self.hsl,
            skin_protect: self.skin_protect,
            skin: self.skin,
            density: self.density,
            rolloff: self.rolloff,
            denoise: self.denoise,
            clarity: self.clarity,
            face_exposure: self.face_exposure,
            background_exposure: self.background_exposure,
            vignette: self.vignette,
            sharpen: self.sharpen,
            grain: self.grain,
            fade: self.fade,
            color_space: self.color_space,
            lut: self.lut,
            lut_input: self.lut_input,
            intensity: self.intensity,
            copy_from_at: self.copy_from_at,
            copy_from_item: self.copy_from_item,
            reset: self.reset,
        };
        let (op, what) = crate::grade_ops::grade_op(&p, &edit, &segs, &places, ask)?;
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, json!({}));
        }
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// The change for one clip as it is, or the changes for the clips on a
/// track as one list of steps (one undo), labelled by `label(count, "V1")`.
fn on_track(
    mut made: Vec<(Operation, String)>,
    track: &Option<String>,
    label: impl FnOnce(usize, &str) -> String,
) -> (Operation, String) {
    match track {
        Some(t) if made.len() > 1 => {
            let label = label(made.len(), &t.to_uppercase());
            let steps = made.into_iter().map(|(op, _)| op).collect();
            (
                Operation::Steps {
                    label: label.clone(),
                    steps,
                },
                label,
            )
        }
        _ => made.remove(0),
    }
}

fn one_or_many<'de, D, T>(d: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany<T> {
        One(T),
        Many(Vec<T>),
    }
    Ok(match Option::<OneOrMany<T>>::deserialize(d)? {
        None => Vec::new(),
        Some(OneOrMany::One(x)) => vec![x],
        Some(OneOrMany::Many(v)) => v,
    })
}

fn number_or_list(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [{ "type": "number" }, { "type": "array", "items": { "type": "number" } }]
    })
}

fn string_or_list(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }]
    })
}

fn d_lut_size() -> usize {
    crate::lut::DEFAULT_SIZE
}

/// Write the grade of a piece of the main video (--at), the first piece of a clip (--media) or a placed picture (--item) as a .cube LUT for the live preview, in .denkocut/cache/luts/ (named by its contents, so the same grade is the same file; the export applies that very file). It holds the whole colour transform (without face and background exposure: with them, `face` gives the LUTs for around the face and inside it, which the export blends with a soft mask around the piece's main face); `spatial` reports the vignette, sharpening and grain that come after it, with the FFmpeg filter graph the export runs (the vignette's mask written beside the LUTs). An ungraded piece gives a LUT that changes nothing.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct LutCmd {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// A placed picture's id, e.g. p12.
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// A clip (e.g. m2): the grade of its first piece in the main video.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Points per side: 17, 33 (the default, what the export uses) or 65.
    #[arg(long, default_value_t = crate::lut::DEFAULT_SIZE)]
    #[serde(default = "d_lut_size")]
    pub size: usize,
}

impl Command for LutCmd {
    const NAME: &'static str = "lut";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        if !crate::lut::SIZES.contains(&self.size) {
            return Err(invalid("--size must be 17, 33 or 65"));
        }
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let place = crate::grade_ops::place(&p, &edit, &segs, self.at, &self.item, &self.media)?;
        let media = crate::grade_ops::media_of(&segs, &place);
        let grade =
            crate::lut::for_media(&p, media, &crate::grade_ops::current(&edit, &segs, &place));
        let file = crate::lut::lut_file(&p, &grade, self.size, true)?;
        let aspect = crate::lut::media_aspect(&p, media).unwrap_or(9.0 / 16.0);
        let face = match crate::lut::face_grades(&grade) {
            Some((outside, inside)) => json!({
                "background": crate::lut::lut_file(&p, &outside, self.size, true)?.path.display().to_string(),
                "face": crate::lut::lut_file(&p, &inside, self.size, true)?.path.display().to_string(),
            }),
            None => Value::Null,
        };
        Ok(json!({
            "path": file.path.display().to_string(),
            "size": file.size,
            "graded": !grade.is_default(),
            "grade": if grade.is_default() { Value::Null } else { serde_json::to_value(&grade)? },
            "spatial": crate::lut::spatial_json(&p, &grade, aspect)?,
            "face": face,
        }))
    }
}

/// Look at one frame's waveform, RGB parade and vectorscope (PNG pictures in .denkocut/cache/scopes/, reused when asked again) and the numbers behind them: luma (min, max, mean and percentiles, 0 to 100), the mean of each channel and of near-neutral pixels by tonal band (equal means neutral), crushed and blown pixels in all and per channel, a flat top (a blown area darkened), saturation and where the colour is, and skin's hue on the Rec. 709 vectorscope with its distance from the skin line. With a face from `faces`, skin and the face's brightness come from inside it. The frame is the main video's at --at, or a clip's at --media and --time. Read the numbers, change the grade, read them again.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ScopesCmd {
    /// Project folder.
    pub project: PathBuf,
    /// A moment of the finished video, in seconds: the main video's picture there.
    #[arg(long)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or a clip (e.g. m2), with --time (`invalid_input` for a sound).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// With --media: seconds into its footage.
    #[arg(long)]
    #[serde(default)]
    pub time: Option<f64>,
    /// Which pictures: waveform, parade, vectorscope (all three when left out).
    #[arg(long, value_enum, value_delimiter = ',')]
    #[serde(default)]
    pub kinds: Vec<crate::scopes::ScopeKind>,
    /// After the clip's grade (true, the default) or the footage as shot (false).
    #[arg(long)]
    #[serde(default)]
    pub graded: Option<bool>,
    /// Width of each picture in pixels, 128 to 2048 (default 512).
    #[arg(long)]
    #[serde(default)]
    pub width: Option<u32>,
}

impl Command for ScopesCmd {
    const NAME: &'static str = "scopes";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let graded = self.graded.unwrap_or(true);
        let shot = match (self.at, &self.media, self.time) {
            (Some(at), None, None) => crate::scopes::shot_at(&p, &edit, at, graded)?,
            (None, Some(m), Some(t)) => crate::scopes::shot_of(&p, &edit, m, t, graded)?,
            _ => return Err(invalid(
                "give either --at <seconds of the finished video>, or --media m1 --time <seconds>",
            )),
        };
        let kinds = if self.kinds.is_empty() {
            crate::scopes::ScopeKind::ALL.to_vec()
        } else {
            self.kinds
        };
        let report =
            crate::scopes::scopes(&ctx.tools, &p, &shot, &kinds, self.width.unwrap_or(512))?;
        Ok(serde_json::to_value(report)?)
    }
}

/// See what happens when: the shots of the main video (a new one at every cut and every change of picture, found on this computer), each with its stretch of its clip's footage (what cut --media --from --to takes), and small stills through them (JPEGs in .denkocut/cache/shots/, about 30 across the video). Look closer with --from and --to (seconds of the finished video) and a still every --every seconds. Use it when the transcript can't tell you, such as a clip with no speech. stills_allowed is true unless the person turned stills off for this video: then don't look at them, and say you can't see the picture here. Only a person changes that, with --allow-stills.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ShotsCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Look closer: from this moment of the finished video, in seconds (with --to).
    #[arg(long)]
    #[serde(default)]
    pub from: Option<f64>,
    /// Look closer: to this moment of the finished video, in seconds (with --from).
    #[arg(long)]
    #[serde(default)]
    pub to: Option<f64>,
    /// Seconds between stills (at least 0.1; at most 40 stills). A dozen across --from..--to, or about 30 across the video, when left out.
    #[arg(long)]
    #[serde(default)]
    pub every: Option<f64>,
    /// One picture of many frames (up to 24, labelled with their times) instead of separate stills, to see movement: when something starts and ends. 24 across --from..--to when --every is left out; --every can go down to 0.04 (frame by frame). `result.sheet`: {path, columns, rows, labelled, cells[] of {cell (from 1 at the top left), at, shot, media, media_time}}.
    #[arg(long)]
    #[serde(default)]
    pub sheet: bool,
    /// Stills of the finished frame for this shape ("16x9" or "9x16"): framing, graphics and captions as they export, instead of the footage. Renders a half-resolution preview first when the edit has changed since the last one, which takes a while on a long video. Use it to check captions and graphics over the picture.
    #[arg(long)]
    #[serde(default)]
    pub target: Option<String>,
    /// A person only: send stills from this video to agents' AI services (true, the default), or stop (false). An agent gets `conflict`.
    #[arg(long)]
    #[serde(default)]
    pub allow_stills: Option<bool>,
}

impl Command for ShotsCmd {
    const NAME: &'static str = "shots";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let mut p = Project::open(&self.project)?;
        if let Some(allow) = self.allow_stills {
            if ctx.author.kind != AuthorKind::Human {
                return Err(conflict(
                    "only a person can turn stills on or off for this video.",
                ));
            }
            p.set_agents_see_stills(allow)?;
            return Ok(json!({ "stills_allowed": allow }));
        }
        let window = match (self.from, self.to) {
            (Some(a), Some(b)) => Some((a, b)),
            (None, None) => None,
            _ => return Err(invalid("give both --from and --to, or neither")),
        };
        let edit = p.edit()?;
        let report = crate::shots::shots(
            &ctx.tools,
            &p,
            &edit,
            window,
            self.every,
            self.sheet,
            self.target.as_deref(),
        )?;
        Ok(serde_json::to_value(report)?)
    }
}

/// Ask DenkoCut's hosted critic to review the finished cut before the person sees it: a second AI pass on DenkoCut's cloud that scores it from 0 to 100 (`verdict` "ready" at 75 or more with nothing to fix) and lists what to change, each note with its time, area, severity ("fix" or "consider"), the problem and the fix. It looks at the timeline as text, the sound's loudness and problems, and stills of the finished frame after each cut (none when the person turned stills off for this video). It renders a half-resolution preview of each version first when the edit changed, which takes a while on a long video. Needs the person signed in to DenkoCut in the app, on Creator or up; each check is paid from their DenkoCut AI balance. Give two to four versions (--version, repeatable; Pro and up) to have them scored together and the best named (`result.best`, `result.why_best`): make the versions with `version --action new`, change the moment each way, check them together, then `version --action switch` to the best. --saved shows the last review of each version (`stale` when it changed since) without asking the critic. --dry-run says what would be sent, without rendering or sending.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct CritiqueCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The versions to check (repeatable, up to 4; two or more are compared). The current version when left out.
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub version: Vec<String>,
    /// The shape to check ("16x9", "9x16" or "1x1"). The project's first output shape when left out.
    #[arg(long)]
    #[serde(default)]
    pub target: Option<String>,
    /// What matters most this time, such as the moment the versions differ in.
    #[arg(long)]
    #[serde(default)]
    pub focus: Option<String>,
    /// Show each version's last review instead of asking for a new one.
    #[arg(long)]
    #[serde(default)]
    pub saved: bool,
    /// Say what would be sent, without rendering or sending anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for CritiqueCmd {
    const NAME: &'static str = "critique";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        if self.saved {
            return Ok(json!({ "reviews": crate::critique::saved(&p)? }));
        }
        let target = match self.target {
            Some(t) => p.target(&t)?.name.clone(),
            None => p
                .file
                .targets
                .first()
                .map(|t| t.name.clone())
                .ok_or_else(|| invalid("the project has no output shape to check"))?,
        };
        let list = p.versions()?;
        let ids = if self.version.is_empty() {
            vec![p.current_version().to_string()]
        } else {
            self.version
        };
        if ids.len() > crate::critique::MAX_VERSIONS {
            return Err(invalid(format!(
                "check at most {} versions at once",
                crate::critique::MAX_VERSIONS
            )));
        }
        let mut chosen: Vec<(String, String)> = Vec::new();
        for id in &ids {
            if chosen.iter().any(|(c, _)| c == id) {
                return Err(invalid(format!("{id} is named twice")));
            }
            chosen.push((id.clone(), crate::versions::find(&list, id)?.name.clone()));
        }
        let notes = crate::notes::load(&p.dir)?.body;
        let notes = Some(notes.trim()).filter(|n| !n.is_empty());
        let focus = self
            .focus
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty());
        if self.dry_run {
            return Ok(json!({
                "dry_run": true,
                "target": target,
                "versions": chosen.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
                "stills_allowed": p.file.agents_see_stills,
                "stills_each": if p.file.agents_see_stills { crate::critique::stills_each(chosen.len()) } else { 0 },
                "notes": notes.is_some(),
                "signed_in": crate::critique::ready().is_ok(),
            }));
        }
        // Before the renders, so a person who isn't signed in hears it straight away.
        crate::critique::ready()?;
        let each = crate::critique::stills_each(chosen.len());
        let mut packets = Vec::with_capacity(chosen.len());
        for (id, name) in &chosen {
            packets.push(crate::critique::packet(ctx, &p, id, name, &target, each)?);
        }
        let (body, stills_sent) = crate::critique::fitting_body(&packets, notes, focus)?;
        ctx.say("Asking the critic");
        let reply = crate::critique::send(&body)?;
        crate::critique::save(&p, &packets, &reply)?;
        Ok(json!({
            "target": target,
            "versions": reply["versions"],
            "best": reply["best"],
            "why_best": reply["why_best"],
            "stills_sent": stills_sent,
            "rubric": reply["rubric"],
        }))
    }
}

/// Match takes to a reference take: each is measured on a few frames through its footage in the edit and given grade values that make it look like the reference: exposure (by the face when both have one from `faces`), temperature and tint (by near-neutral pixels when both have enough, so a coloured shirt isn't read as a cast) and contrast; saturation is left as it is. When both show skin, the hue of the reds and oranges (`skin_hue`) to turn its skin towards the reference's (not when its skin is protected). Records one change with a grade per take ("Match all takes to take-3.mp4"). --dry-run shows the values and the measurements without recording anything.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct MatchCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The reference take (e.g. m3; `not_found` when it isn't in the project).
    #[arg(long)]
    pub to: String,
    /// Only these takes (repeatable, e.g. --media m1 --media m2). Every other video in the main video when left out.
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub media: Vec<String>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show each take's values and measurements without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for MatchCmd {
    const NAME: &'static str = "match";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let has_picture = |id: &str| -> Result<()> {
            if p.media(id)?.info.has_video {
                Ok(())
            } else {
                Err(invalid(format!("{id} has no picture to match")))
            }
        };
        has_picture(&self.to)?;
        let all = self.media.is_empty();
        let takes: Vec<String> = if all {
            let mut ids: Vec<String> = Vec::new();
            for s in render::segments(&p, &edit) {
                let video = p.media(&s.media_id).is_ok_and(|m| m.info.has_video);
                if video && s.media_id != self.to && !ids.contains(&s.media_id) {
                    ids.push(s.media_id);
                }
            }
            ids
        } else {
            let mut ids = self.media.clone();
            ids.dedup();
            for id in &ids {
                has_picture(id)?;
                if *id == self.to {
                    return Err(invalid(format!(
                        "{id} is the reference; match other takes to it"
                    )));
                }
            }
            ids
        };
        if takes.is_empty() {
            return Err(invalid(format!(
                "nothing to match: the main video has no other video than {}",
                self.to
            )));
        }
        ctx.say(&format!(
            "Measuring {} and {} take(s) ...",
            self.to,
            takes.len()
        ));
        let matched = crate::matching::match_takes(&ctx.tools, &p, &edit, &self.to, &takes)?;
        let reference = json!({ "media_id": self.to, "measured": matched.reference });
        if self.dry_run {
            return Ok(json!({
                "dry_run": true,
                "reference": reference,
                "corrections": matched.corrections,
            }));
        }
        let to = piece_ops::name_of(&p, &self.to)?;
        let label = if all {
            format!("Match all takes to {to}")
        } else {
            let names = takes
                .iter()
                .map(|id| piece_ops::name_of(&p, id))
                .collect::<Result<Vec<_>>>()?;
            format!("Match {} to {to}", names.join(", "))
        };
        // Always a list of steps, one grade per take, even for one take.
        let op = Operation::Steps {
            label: label.clone(),
            steps: matched
                .corrections
                .iter()
                .map(|c| Operation::SetGrade {
                    range: None,
                    media: Some(c.media_id.clone()),
                    item: None,
                    grade: Box::new(c.change.clone()),
                    reset: false,
                })
                .collect(),
        };
        let reason = self.reason.unwrap_or(label);
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        out["reference"] = reference;
        out["corrections"] = serde_json::to_value(&matched.corrections)?;
        Ok(out)
    }
}

/// Split a clip in two at a moment of the finished video: the main video (by default) or something placed (--item). Each part can then be trimmed, moved or deleted on its own.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Split {
    /// Project folder.
    pub project: PathBuf,
    /// Where to split, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    pub at: f64,
    /// Split this placed item (its id, e.g. p12) instead of the main video.
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Split {
    const NAME: &'static str = "split";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        check_finite("at", self.at)?;
        let (op, what) = match &self.item {
            Some(id) => split_placed(&p, &edit, &segs, id, self.at)?,
            None => split_piece(&p, &segs, self.at)?,
        };
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Split a placed item `at` seconds of the finished video.
fn split_placed(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    id: &str,
    at: f64,
) -> Result<(Operation, String)> {
    let r = placed_now(edit, segs, id)?;
    let name = crate::graphics::item_name(p, &r.placed)?;
    let offset = at - r.out_start;
    if offset < edit::MIN_SEGMENT || r.out_end - at < edit::MIN_SEGMENT {
        return Err(invalid(format!(
            "split {name} at least {} s inside it: it plays from {} to {}",
            edit::MIN_SEGMENT,
            clock(r.out_start),
            clock(r.out_end)
        )));
    }
    let anchor = layout::source_at(segs, at).ok_or_else(|| conflict("the main video is empty"))?;
    Ok((
        Operation::SplitPlaced {
            id: id.to_string(),
            offset: round3(offset),
            at: anchor,
        },
        format!("Split {name} at {}", clock(at)),
    ))
}

/// Split the piece of the main video playing `at` seconds into the finished video.
fn split_piece(p: &Project, segs: &[TimelineSegment], at: f64) -> Result<(Operation, String)> {
    let i = piece_at(segs, at)?;
    let s = &segs[i];
    let name = file_name(&p.media(&s.media_id)?.path);
    if at - s.out_start < edit::MIN_SEGMENT || s.out_end - at < edit::MIN_SEGMENT {
        return Err(invalid(format!(
            "that's at the edge of a piece of {name}: split at least {} s inside it",
            edit::MIN_SEGMENT
        )));
    }
    Ok((
        Operation::Split {
            at: SourcePoint {
                media_id: s.media_id.to_string(),
                time: round3(s.src_at(at)),
            },
        },
        format!("Split {name} at {}", clock(at)),
    ))
}

/// Trim the start or end of a clip by dragging an edge: a piece of the main video (--at, any time inside it; the clips after it move up or back) or something placed (--item). Positive --by moves the edge later, negative earlier. With --ripple, items after a placed one on its track move along.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Trim {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece to trim, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Trim this placed item instead (its id, e.g. p12).
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// "start" or "end".
    #[arg(long, value_enum)]
    pub edge: Edge,
    /// How far to move the edge, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    pub by: f64,
    /// For a placed item: move the items after it on its track along.
    #[arg(long)]
    #[serde(default)]
    pub ripple: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Trim {
    const NAME: &'static str = "trim";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        check_finite("by", self.by)?;
        let end = self.edge == Edge::End;
        let (op, what) = match &self.item {
            Some(id) => trim_placed(&p, &edit, &segs, id, end, self.by, self.ripple)?,
            None => trim_piece(&p, &edit, &segs, self.at, end, self.by)?,
        };
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Trim the start or end of a placed item by `by` seconds of the finished video.
fn trim_placed(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    id: &str,
    end: bool,
    by: f64,
    ripple: bool,
) -> Result<(Operation, String)> {
    let which = if end { "end" } else { "start" };
    let r = placed_now(edit, segs, id)?;
    let media = p.media(&r.placed.media_id)?.clone();
    let name = file_name(&media.path);
    let speed = r.placed.speed;
    let still = media.kind == MediaKind::Image;
    let length = r.placed.length;
    let mut steps = Vec::new();
    let moved;
    // Without --ripple an item can't grow into the next or previous one on its track.
    let (others, _) = layout::resolve(edit, segs);
    let same_track = || {
        others
            .iter()
            .filter(|o| o.placed.track == r.placed.track && o.placed.id != *id)
    };
    let next_start = same_track()
        .filter(|o| o.out_start >= r.out_end - 0.01)
        .map(|o| o.out_start)
        .fold(f64::INFINITY, f64::min);
    let prev_end = same_track()
        .filter(|o| o.out_end <= r.out_start + 0.01)
        .map(|o| o.out_end)
        .fold(f64::NEG_INFINITY, f64::max);
    if end {
        let mut room = if still {
            3600.0
        } else {
            (media.info.duration - r.placed.src_in) / speed
        };
        if !ripple {
            room = room.min(next_start - r.out_start);
        }
        let new_len = clamp_checked(length + by, 0.1, room.max(0.1), || {
            format!("{name} can't be trimmed that way: its footage ends")
        })?;
        moved = new_len - length;
        steps.push(Operation::SetPlaced {
            id: id.to_string(),
            at: None,
            src_in: None,
            length: Some(round3(new_len)),
            speed: None,
            gain_db: None,
        });
        if ripple {
            steps.extend(shift_after(
                edit,
                segs,
                &r.placed.track,
                id,
                r.out_end,
                moved,
            ));
        }
    } else {
        let mut earliest = if still {
            -r.out_start
        } else {
            (-r.placed.src_in / speed).max(-r.out_start)
        };
        if !ripple && prev_end.is_finite() {
            earliest = earliest.max(prev_end - r.out_start);
        }
        let by = clamp_checked(by, earliest, length - 0.1, || {
            format!("{name} can't be trimmed further that way: it's as short as it can be")
        })?;
        moved = by;
        let src_in = (!still).then(|| round3(r.placed.src_in + by * speed));
        if ripple {
            steps.push(Operation::SetPlaced {
                id: id.to_string(),
                at: None,
                src_in,
                length: Some(round3(length - by)),
                speed: None,
                gain_db: None,
            });
            steps.extend(shift_after(edit, segs, &r.placed.track, id, r.out_end, -by));
        } else {
            let at = layout::source_at(segs, r.out_start + by)
                .ok_or_else(|| conflict("the main video is empty"))?;
            steps.push(Operation::SetPlaced {
                id: id.to_string(),
                at: Some(at),
                src_in,
                length: Some(round3(length - by)),
                speed: None,
                gain_db: None,
            });
        }
    }
    if by.abs() < 0.0005 {
        return Err(invalid("--by is 0: nothing to trim"));
    }
    if moved.abs() < 0.001 || moved * by < 0.0 {
        return Err(invalid(format!(
            "{name} can't be trimmed further that way: it meets the next item, or its footage ends"
        )));
    }
    Ok((
        as_one("Trim", steps),
        format!("Trimmed the {which} of {name} by {moved:+.2} s"),
    ))
}

/// Trim the start or end of the main-video piece playing at `at` by `by`
/// seconds of the finished video, on the frame grid. The pieces after it move.
fn trim_piece(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    at: Option<f64>,
    end: bool,
    by: f64,
) -> Result<(Operation, String)> {
    let which = if end { "end" } else { "start" };
    let at =
        at.ok_or_else(|| invalid("give --at (a time inside a piece of the main video) or --item"))?;
    if by.abs() < 0.0005 {
        return Err(invalid("--by is 0: nothing to trim"));
    }
    let i = piece_at(segs, at)?;
    let s = segs[i].clone();
    let media = p.media(&s.media_id)?;
    let name = file_name(&media.path);
    let fps = render::choose_fps(p, edit);
    let (lo, hi) = piece_room(segs, i, render::last_frame_end(media.info.duration, fps));
    let fps = fps as f64;
    let grid = |x: f64| (x * fps).round() / fps;
    let min = edit::MIN_SEGMENT;
    let too_short = || {
        format!(
                "this piece of {name} can't be trimmed that way: it's {:.2} s long, and a piece is at least {} s, with no free footage on that side",
                s.src_end - s.src_start,
                min
            )
    };
    let mut steps = Vec::new();
    let mut carried = Vec::new();
    let (from, to) = if end {
        let ne = clamp_checked(
            grid(s.src_end + by * s.speed),
            s.src_start + min,
            hi,
            too_short,
        )?;
        // Holding the minimum length can't be allowed to move the edge
        // the other way.
        if (ne - s.src_end) * by < 0.0 {
            return Err(invalid(too_short()));
        }
        if ne < s.src_end {
            steps.push(remove_step(&s.media_id, ne, s.src_end, "trim"));
        } else if ne > s.src_end {
            steps.extend(grow_steps(edit, &s.media_id, s.src_end, ne));
        }
        (s.src_end.min(ne), s.src_end.max(ne))
    } else {
        let ns = clamp_checked(
            grid(s.src_start + by * s.speed),
            lo,
            s.src_end - min,
            too_short,
        )?;
        if (ns - s.src_start) * by < 0.0 {
            return Err(invalid(too_short()));
        }
        if ns > s.src_start {
            steps.push(remove_step(&s.media_id, s.src_start, ns, "trim"));
        } else if ns < s.src_start {
            steps.extend(grow_steps(edit, &s.media_id, ns, s.src_start));
        }
        carried = carry_transition(
            edit,
            &s.media_id,
            s.src_start,
            ns,
            render::choose_fps(p, edit),
        );
        (s.src_start.min(ns), s.src_start.max(ns))
    };
    if steps.is_empty() || to - from < 0.001 {
        return Err(invalid(format!(
                "{name} can't be trimmed further that way: there's no more footage there, or the piece is as short as it can be"
            )));
    }
    let grew = matches!(steps.last(), Some(Operation::RestoreRanges { .. }));
    let (new_a, new_b) = if end {
        (s.src_start, if grew { to } else { from })
    } else {
        (if grew { from } else { to }, s.src_end)
    };
    if grew && (s.speed - 1.0).abs() > 1e-6 {
        steps.push(Operation::SetSpeed {
            media_id: s.media_id.to_string(),
            start: round3(new_a),
            end: round3(new_b),
            speed: s.speed,
        });
    }
    if grew {
        steps.extend(keep_piece(edit, segs, i, new_a, new_b));
    }
    let moved = (to - from) / s.speed * if grew == end { 1.0 } else { -1.0 };
    steps.extend(carried);
    Ok((
        as_one("Trim", steps),
        format!("Trimmed the {which} of {name} by {moved:+.2} s"),
    ))
}

/// Slip a clip: keep where it sits and how long it is, but show an earlier or later part of its footage. --by is in seconds of footage (positive shows later footage). Works on a piece of the main video (--at, any time inside it) or a placed video or sound (--item).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Slip {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Slip this placed item instead (its id, e.g. p12).
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Seconds of footage to slip by.
    #[arg(long, allow_hyphen_values = true)]
    pub by: f64,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for Slip {
    const NAME: &'static str = "slip";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        check_finite("by", self.by)?;
        let (op, what) = match &self.item {
            Some(id) => slip_placed(&p, &edit, &segs, id, self.by)?,
            None => slip_piece(&p, &edit, &segs, self.at, self.by)?,
        };
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Slip a placed video or sound by `by` seconds of its footage.
fn slip_placed(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    id: &str,
    by: f64,
) -> Result<(Operation, String)> {
    let r = placed_now(edit, segs, id)?;
    let media = p.media(&r.placed.media_id)?.clone();
    let name = file_name(&media.path);
    if media.kind == MediaKind::Image {
        return Err(invalid(format!(
            "{name} is a still: there's no other footage to slip to"
        )));
    }
    let room = (media.info.duration - r.placed.length * r.placed.speed).max(0.0);
    let src_in = clamp_checked(r.placed.src_in + by, 0.0, room, || {
        format!("{name} has no more footage to slip to")
    })?;
    if (src_in - r.placed.src_in).abs() < 0.001 {
        return Err(invalid(format!("{name} has no more footage on that side")));
    }
    Ok((
        Operation::SetPlaced {
            id: id.to_string(),
            at: None,
            src_in: Some(round3(src_in)),
            length: None,
            speed: None,
            gain_db: None,
        },
        format!("Slipped {name} by {:+.2} s", src_in - r.placed.src_in),
    ))
}

/// Slip the main-video piece playing at `at` by `by` seconds of footage,
/// keeping where it sits and how long it is.
fn slip_piece(
    p: &Project,
    edit: &Edit,
    segs: &[TimelineSegment],
    at: Option<f64>,
    by: f64,
) -> Result<(Operation, String)> {
    let at =
        at.ok_or_else(|| invalid("give --at (a time inside a piece of the main video) or --item"))?;
    let i = piece_at(segs, at)?;
    let s = segs[i].clone();
    let media = p.media(&s.media_id)?;
    let name = file_name(&media.path);
    let fps = render::choose_fps(p, edit);
    let (lo, hi) = piece_room(segs, i, render::last_frame_end(media.info.duration, fps));
    let fps = fps as f64;
    let wanted = (by * fps).round() / fps;
    let by = clamp_checked(wanted, lo - s.src_start, hi - s.src_end, || {
        format!("{name} has no more footage on either side of this piece")
    })?;
    if by.abs() < 0.001 {
        let side_end = if wanted > 0.0 { s.src_end } else { s.src_start };
        let held = segs.iter().any(|x| {
            x.media_id == s.media_id
                && ((x.src_start - side_end).abs() < 0.002 || (x.src_end - side_end).abs() < 0.002)
                && (x.src_start - s.src_start).abs() > 0.002
        });
        return Err(invalid(if held {
            format!("the footage on that side of this piece of {name} plays in the piece next to it. Trim that piece first")
        } else {
            format!("{name} has no more footage on that side of this piece")
        }));
    }
    let (a, b) = (s.src_start, s.src_end);
    // Bring in the new side first, then take away the old one: right
    // even when the slip is longer than the piece.
    let mut steps = if by > 0.0 {
        grow_steps(edit, &s.media_id, b, b + by)
    } else {
        grow_steps(edit, &s.media_id, a + by, a)
    };
    steps.push(if by > 0.0 {
        remove_step(&s.media_id, a, a + by, "slip")
    } else {
        remove_step(&s.media_id, b + by, b, "slip")
    });
    if (s.speed - 1.0).abs() > 1e-6 {
        steps.push(Operation::SetSpeed {
            media_id: s.media_id.to_string(),
            start: round3(a + by),
            end: round3(b + by),
            speed: s.speed,
        });
    }
    steps.extend(keep_piece(edit, segs, i, a + by, b + by));
    steps.extend(carry_transition(
        edit,
        &s.media_id,
        a,
        a + by,
        render::choose_fps(p, edit),
    ));
    Ok((
        as_one("Slip", steps),
        format!("Slipped {name} by {by:+.2} s"),
    ))
}

/// Change how a clip plays: a piece of the main video (--at, any time inside it) or a placed video or sound (--item). --percent from 10 to 400 (100 is normal); --ramp-to ramps the speed from --percent at its start to this at its end, in 8 steps (main video only; 0 takes the ramp away); --reverse plays it backwards; --smooth makes slow motion with frames made in between; --keep-pitch false lets the sound's pitch follow the speed. Options left out keep their value. For a placed item, --ripple (on by default) moves the items after it on its track by as much as it grows or shrinks; the main video always closes up. Answers with the length before and after.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Speed {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Change this placed item instead (its id, e.g. p12).
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Or every clip on a track, as one change that one undo takes back: v1 or a1 (every piece of the main video) or another track's id (every item on it). Clips the change doesn't fit are left out. (`invalid_input` when none fit). On a placed track each item moves from where the one before it left it, and `before_seconds` and `after_seconds` add up every clip changed.
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// Speed in percent, 10 to 400: 50 is half speed, 200 double. Left out, it keeps its speed.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub percent: Option<f64>,
    /// Ramp to this speed in percent (10 to 400) by the end of the piece, from --percent at its start, in 8 steps. 0 takes the ramp away.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub ramp_to: Option<f64>,
    /// Play it backwards, picture and sound (true or false).
    #[arg(long)]
    #[serde(default)]
    pub reverse: Option<bool>,
    /// Smooth slow motion: frames made in between by motion interpolation, below 100% (true or false).
    #[arg(long)]
    #[serde(default)]
    pub smooth: Option<bool>,
    /// The sound keeps its pitch at another speed (true, the default) or follows it like a tape (false).
    #[arg(long)]
    #[serde(default)]
    pub keep_pitch: Option<bool>,
    /// For a placed item: move the items after it on its track as it grows or shrinks (true, the default, or false).
    #[arg(long)]
    #[serde(default)]
    pub ripple: Option<bool>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change and the length before and after without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Speed {
    const NAME: &'static str = "speed";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let targets = piece_ops::targets(&edit, &segs, self.at, &self.item, &self.track)?;
        let ask = piece_ops::SpeedAsk {
            percent: self.percent,
            ramp_to: self.ramp_to,
            reverse: self.reverse,
            smooth: self.smooth,
            keep_pitch: self.keep_pitch,
            ripple: self.ripple.unwrap_or(true),
        };
        // Pieces are their footage, so each is worked out on the edit as it
        // is. A placed item's change moves the items after it, so each is
        // worked out on the edit the ones before it left.
        let mut running = edit.clone();
        let mut before = 0.0;
        let mut warnings: Vec<String> = Vec::new();
        let made = piece_ops::each(&targets, |t| {
            let (op, what, length, more) = match t {
                piece_ops::Target::Piece(_) => piece_ops::speed(&p, &edit, &segs, t, &ask)?,
                piece_ops::Target::Item(r) => {
                    let now_segs = render::segments(&p, &running);
                    let now = placed_now(&running, &now_segs, &r.placed.id)?;
                    let now = piece_ops::Target::Item(Box::new(now));
                    piece_ops::speed(&p, &running, &now_segs, &now, &ask)?
                }
            };
            running = piece_ops::preview(&running, &op);
            before += length;
            for w in more {
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
            Ok((op, what))
        })?;
        let after: f64 = made
            .iter()
            .map(|(op, _)| {
                let (range, item) = piece_ops::speed_subject(op);
                piece_ops::length_in(&p, &running, range.as_ref(), item.as_deref())
            })
            .sum();
        let percent = self.percent;
        let (op, what) = on_track(made, &self.track, |n, track| match percent {
            Some(x) => format!("Played {n} clips on {track} at {x:.0}%"),
            None => format!("Changed how {n} clips on {track} play"),
        });
        let lengths = json!({
            "before_seconds": round3(before),
            "after_seconds": round3(after),
            "warnings": warnings,
        });
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, lengths);
        }
        let reason = self.reason.unwrap_or(what);
        let mut result = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        result["before_seconds"] = lengths["before_seconds"].clone();
        result["after_seconds"] = lengths["after_seconds"].clone();
        result["warnings"] = lengths["warnings"].clone();
        Ok(result)
    }
}

/// A value a keyframe can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum KeyValue {
    X,
    Y,
    Scale,
    Rotation,
    Opacity,
}

impl KeyValue {
    fn name(self) -> &'static str {
        match self {
            KeyValue::X => "x",
            KeyValue::Y => "y",
            KeyValue::Scale => "scale",
            KeyValue::Rotation => "rotation",
            KeyValue::Opacity => "opacity",
        }
    }
}

/// How a placed picture mixes with what's under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Add,
    Difference,
}

impl BlendMode {
    fn name(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::SoftLight => "soft-light",
            BlendMode::Add => "add",
            BlendMode::Difference => "difference",
        }
    }
}

/// Move, size, turn, fade or crop a picture: a piece of the main video (--at, any time inside it; it sits on black) or a placed picture (--item; it can also --blend with what's under it). Values left out keep theirs. --key <seconds> makes the values given a keyframe at that moment instead (with no values, the values there now); between keyframes values change evenly, and before the first and after the last they hold. Position, scale, rotation and opacity can be keyframed; crop and blend can't. --remove-key <seconds> takes a keyframe away (with --only x,y,scale,rotation,opacity, just those of its values; it goes when none are left); --reset puts every value back (add --key with any time to take away the keyframes too).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct TransformCmd {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Change this placed picture instead (its id, e.g. p12).
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Or every clip on a track, as one change that one undo takes back: v1 or a1 (every piece of the main video) or another track's id (every item on it). Clips the change doesn't fit are left out. (`invalid_input` when none fit). Not with --key or --remove-key.
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// Move right (positive) or left, in percent of the frame's width, -100 to 100. 0 is centred.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub x: Option<f64>,
    /// Move down (positive) or up, in percent of the frame's height, -100 to 100. 0 is centred.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub y: Option<f64>,
    /// Size in percent, 1 to 400 (100 is as it is).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub scale: Option<f64>,
    /// Clockwise turn in degrees, -360 to 360.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub rotation: Option<f64>,
    /// Opacity in percent, 0 (invisible) to 100.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub opacity: Option<f64>,
    /// Percent of the width cut off the left edge, 0 to 50.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub crop_left: Option<f64>,
    /// Percent of the width cut off the right edge, 0 to 50.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub crop_right: Option<f64>,
    /// Percent of the height cut off the top, 0 to 50.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub crop_top: Option<f64>,
    /// Percent of the height cut off the bottom, 0 to 50.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub crop_bottom: Option<f64>,
    /// How a placed picture mixes with what's under it: normal, multiply, screen, overlay, soft-light, add or difference.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub blend: Option<BlendMode>,
    /// Make the values a keyframe at this time, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub key: Option<f64>,
    /// Take away the keyframe at this time (within a frame), in seconds of the finished video. `not_found` when there's none.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub remove_key: Option<f64>,
    /// With --remove-key: take only these values out of the keyframe, e.g. x,y (x, y, scale, rotation, opacity). It goes when it holds none; `not_found` when it holds none of them.
    #[arg(long, value_enum, value_delimiter = ',')]
    #[serde(default)]
    pub only: Vec<KeyValue>,
    /// Put every value back to its default (with --key, take every keyframe away too).
    #[arg(long)]
    #[serde(default)]
    pub reset: bool,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for TransformCmd {
    const NAME: &'static str = "transform";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let targets = piece_ops::targets(&edit, &segs, self.at, &self.item, &self.track)?;
        if self.track.is_some() && (self.key.is_some() || self.remove_key.is_some()) {
            return Err(invalid(
                "--key and --remove-key are moments of one clip: give --at or --item",
            ));
        }
        let ask = piece_ops::TransformAsk {
            values: crate::model::TransformValues {
                x: self.x,
                y: self.y,
                scale: self.scale,
                rotation: self.rotation,
                opacity: self.opacity,
                crop_left: self.crop_left,
                crop_right: self.crop_right,
                crop_top: self.crop_top,
                crop_bottom: self.crop_bottom,
                blend: self.blend.map(|b| b.name().to_string()),
            },
            key: self.key,
            remove_key: self.remove_key,
            only: self.only.iter().map(|v| v.name().to_string()).collect(),
            reset: self.reset,
        };
        let made = piece_ops::each(&targets, |t| {
            piece_ops::transform(&p, &edit, &segs, t, ask.clone())
        })?;
        let (op, what) = on_track(made, &self.track, |n, track| {
            if ask.reset {
                format!("Reset the transform of {n} clips on {track}")
            } else {
                format!("Transformed {n} clips on {track}")
            }
        });
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, json!({}));
        }
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Skills: a way of doing a job, written as plain steps any agent follows. The person's personal skills are on this computer and work in every project; a project's own are kept with it (and win over a personal one of the same name); DenkoCut's own are built in (scope `builtin`, such as `editing-taste`) and give way to a person's skill of the same name. --action list gives each one's `name`, `description`, `scope` and `path`; show gives one with its `body` (the steps), and a built-in one's `parts` (its other files, each read with --part): read it and follow it when the person names it or the brief matches its description; save writes one (a new one, or over one of that name), for when the person asks to keep a way of working; remove deletes one.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct SkillCmd {
    /// Project folder (needed for project skills; list and show also look there).
    #[serde(default)]
    pub project: Option<PathBuf>,
    /// list, show, save or remove.
    #[arg(long, value_enum)]
    pub action: SkillAction,
    /// The skill's name: lowercase letters, digits and dashes (e.g. weekly-show).
    #[arg(long)]
    #[serde(default)]
    pub name: Option<String>,
    /// save: one line on what it's for, so an agent knows when to use it.
    #[arg(long)]
    #[serde(default)]
    pub description: Option<String>,
    /// save: the steps, in plain words.
    #[arg(long)]
    #[serde(default)]
    pub body: Option<String>,
    /// save: read the steps from this file instead.
    #[arg(long)]
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// save and remove: personal (this computer's, the default) or project.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub scope: Option<SkillScope>,
    /// show: one of a built-in skill's parts instead, e.g. review or playbooks/interview.
    #[arg(long)]
    #[serde(default)]
    pub part: Option<String>,
}

impl Command for SkillCmd {
    const NAME: &'static str = "skill";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        use crate::skills::{self, Places, Scope};
        let project = self.project.as_deref().map(Project::open).transpose()?;
        let at = Places {
            personal: skills::personal_folder()?,
            project: project.as_ref(),
        };
        let scope = match self.scope {
            Some(SkillScope::Project) => Scope::Project,
            _ => Scope::Personal,
        };
        let name = || {
            self.name
                .clone()
                .ok_or_else(|| invalid("give --name (e.g. weekly-show)"))
        };
        match self.action {
            SkillAction::List => Ok(json!({ "skills": skills::list(&at)? })),
            SkillAction::Show => match &self.part {
                Some(part) => {
                    let name = name()?;
                    let body = skills::part(&name, part)?;
                    Ok(
                        json!({ "name": name, "part": part.trim().trim_end_matches(".md"), "body": body }),
                    )
                }
                None => Ok(json!(skills::show(&at, &name()?)?)),
            },
            SkillAction::Save => {
                let body = match (&self.body, &self.file) {
                    (Some(b), None) => b.clone(),
                    (None, Some(f)) => std::fs::read_to_string(f)?,
                    _ => return Err(invalid("give the steps as --body or --file, not both")),
                };
                let description = self.description.clone().unwrap_or_default();
                Ok(json!(skills::save(
                    &at,
                    scope,
                    &name()?,
                    &description,
                    &body
                )?))
            }
            SkillAction::Remove => {
                let name = name()?;
                skills::remove(&at, scope, &name)?;
                Ok(json!({ "removed": name }))
            }
        }
    }
}

/// Clean up a clip's sound, on this computer: --clean noise takes steady background noise out (hum, hiss, fans, traffic), voice does that and also turns the clip's sound well down between the words of its transcript (room sound and chatter in the pauses drop away; without a transcript it only takes the noise out), off plays it as recorded. After the cleanup, --tone auto cuts low rumble (a high-pass at 80 Hz) and, measured against the standard speech spectrum, only what's out of it by over 3 dB: mud (250 Hz), boxiness (500 Hz) and harshness (4 kHz) by 2 to 6 dB, and a dull top lifted 1 to 3 dB; --even light or medium evens the voice out: dynamic cuts of mud and s sounds only when they jump (at most about 3 or 6 dB), then a gentle compressor that keeps its level. Settings left out keep theirs. It applies to the whole clip, wherever it's used, in the preview and the export. The sound is made once (it can take a minute for a long clip) and the footage is never changed. `result.shaped[]`: each clip's `media` and the FFmpeg `filters` Tone and Even out chose for it.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct VoiceCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The clip (its id, e.g. m1).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Or every clip with sound on a track, as one change: v1 or a1 (the main video's clips) or another track's id (the clips placed on it).
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// noise, voice or off (left out: keeps the clip's).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub clean: Option<VoiceChoice>,
    /// auto or off (left out: keeps the clip's).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub tone: Option<ToneChoice>,
    /// light, medium or off (left out: keeps the clip's).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub even: Option<EvenChoice>,
    /// light (the default: about 6 dB of the noise out and the room kept; voice lowers the pauses about 8 dB) or strong (as much noise out as it can; voice lowers the pauses 26 dB).
    #[arg(long, value_enum, default_value = "light")]
    #[serde(default)]
    pub strength: VoiceStrength,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change without cleaning or recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for VoiceCmd {
    const NAME: &'static str = "voice";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        if self.clean.is_none() && self.tone.is_none() && self.even.is_none() {
            return Err(invalid("give --clean, --tone or --even"));
        }
        let clean = self.clean.map(|c| match c {
            VoiceChoice::Off => "off",
            VoiceChoice::Noise => "noise",
            VoiceChoice::Voice => "voice",
        });
        let strength = match self.strength {
            VoiceStrength::Light => "light",
            VoiceStrength::Strong => "strong",
        };
        let p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let settings = |id: &str| -> crate::model::VoiceClean {
            let now = crate::voice::clean_of(&edit, id);
            let clean = clean
                .map(str::to_string)
                .or_else(|| now.map(|v| v.clean.clone()))
                .unwrap_or_else(|| "off".into());
            let strength = match self.clean {
                Some(_) => Some(strength.to_string()),
                None => now.and_then(|v| v.strength.clone()),
            }
            .filter(|_| clean != "off");
            crate::model::VoiceClean {
                media_id: id.to_string(),
                clean,
                strength,
                tone: match self.tone {
                    Some(ToneChoice::Off) => None,
                    Some(ToneChoice::Auto) => Some("auto".into()),
                    None => now.and_then(|v| v.tone.clone()),
                },
                even: match self.even {
                    Some(EvenChoice::Off) => None,
                    Some(EvenChoice::Light) => Some("light".into()),
                    Some(EvenChoice::Medium) => Some("medium".into()),
                    None => now.and_then(|v| v.even.clone()),
                },
            }
        };
        let has_sound = |id: &str| -> Result<bool> {
            let m = p.media(id)?;
            Ok(m.kind != MediaKind::Image && m.info.has_audio)
        };
        let clips: Vec<String> = match (&self.media, &self.track) {
            (Some(m), None) => {
                if !has_sound(m)? {
                    return Err(invalid(format!("{m} has no sound to clean up")));
                }
                vec![m.clone()]
            }
            (None, Some(t)) => {
                let segs = render::segments(&p, &edit);
                let mut ids: Vec<String> = Vec::new();
                for target in piece_ops::track_targets(&edit, &segs, t)? {
                    let id = match target {
                        piece_ops::Target::Piece(i) => segs[i].media_id.clone(),
                        piece_ops::Target::Item(r) => r.placed.media_id.clone(),
                    };
                    if !ids.contains(&id) && has_sound(&id)? {
                        ids.push(id);
                    }
                }
                if ids.is_empty() {
                    return Err(invalid(format!(
                        "{} has no sound to clean up",
                        t.to_uppercase()
                    )));
                }
                ids
            }
            _ => return Err(invalid("give --media (a clip) or --track, one of them")),
        };
        let wanted: Vec<crate::model::VoiceClean> = clips.iter().map(|id| settings(id)).collect();
        let made: Vec<(Operation, String)> = wanted
            .iter()
            .map(|v| {
                let op = Operation::SetVoice {
                    media_id: v.media_id.clone(),
                    clean: v.clean.clone(),
                    strength: v.strength.clone(),
                    tone: v.tone.clone(),
                    even: v.even.clone(),
                };
                let (what, _) = edit::summarize(&op);
                (op, what)
            })
            .collect();
        let (op, what) = on_track(made, &self.track, |n, track| match clean {
            Some("off") => format!("Played the sound of {n} clips on {track} as recorded"),
            Some("noise") => format!("Took the background noise out of {n} clips on {track}"),
            Some(_) => format!("Cleaned up the voice in {n} clips on {track}"),
            None => format!("Set the voice in {n} clips on {track}"),
        });
        if self.dry_run {
            return piece_ops::dry_run(
                &p,
                &edit,
                &op,
                json!({ "runs": "on this computer; nothing is uploaded" }),
            );
        }
        // Make the sound first, so a failure records nothing and the preview is ready.
        let progress = |text: &str| ctx.say(text);
        let mut shaped = Vec::new();
        for v in &wanted {
            if v.clean == "off" && v.tone.is_none() && v.even.is_none() {
                continue;
            }
            let t = crate::voice::Treatment {
                media_id: v.media_id.clone(),
                clean: Some(v.clone()),
                channel: crate::voice::channel_of(&edit, &v.media_id).map(str::to_string),
            };
            crate::voice::ensure(&ctx.tools, &p, &t, &progress)?;
            if v.tone.is_some() || v.even.is_some() {
                shaped.push(json!({
                    "media": v.media_id,
                    "filters": crate::voice::chosen_filters(&p, &t)?,
                }));
            }
        }
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let reason = self.reason.unwrap_or(what);
        let mut result = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        if !shaped.is_empty() {
            result["shaped"] = json!(shaped);
        }
        Ok(result)
    }
}

/// Measure clips' sound, for deciding what to clean, level, match or choose without hearing it: per clip, the voice while words play (`speech_lufs`), the room in pauses of 0.6 s or more (`room_lufs`), how far the voice stands above it (`voice_over_room_db`), its integrated loudness, true peak (`may_clip` at or above -0.5 dBTP), and for two channels each one's level, how alike they are (1 the same sound, near 0 unrelated) and `differ` (likely two different mics: try `channel`). A clip with a cleanup also has the cleaned sound measured (`cleaned`, once it's made). Speech and room need a transcript. Each file is measured once and kept. `result`: {clips: [{media, path, speech_lufs, room_lufs, voice_over_room_db, loudness_lufs, true_peak_dbtp, may_clip, channels, stereo, voice, cleaned}]}. With --mix, the whole edit's mix instead, as an export would level it, without rendering a file (one pass over the sound; kept until the mix changes): `result`: {mix: {loudness: {target_lufs, measured_lufs, measured_true_peak_dbtp, measured_range_lu, speech_lufs, plain_gain, flags: [{kind, from, to, db}]}, gain_db, room_tones: {media: file}}}. `flags` are what a listener would notice, in seconds of the finished video: quiet_words (a line `db` under the talk), music_close (placed sound only `db` under the voice while words play), loud_stretch (a stretch without words `db` over the talk), hole (a drop to silence or `db` under the room), jump_at_cut (the room steps `db` at a cut). `gain_db` is what the export adds to reach its target.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct SoundCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Only this clip (its id, e.g. m1); every clip with sound when left out.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// Measure the whole edit's mix instead of its clips (not with --media).
    #[arg(long, conflicts_with = "media")]
    #[serde(default)]
    pub mix: bool,
}

impl Command for SoundCmd {
    const NAME: &'static str = "sound";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let say = |text: &str| ctx.say(text);
        if self.mix {
            if self.media.is_some() {
                return Err(invalid("--mix measures the whole edit: leave out --media"));
            }
            return Ok(json!({ "mix": render::measure_mix(&ctx.tools, &p, &say)? }));
        }
        let clips = crate::sound_report::report(&ctx.tools, &p, self.media.as_deref(), &say)?;
        Ok(json!({ "clips": clips }))
    }
}

fn d_pip_size() -> f64 {
    30.0
}

/// Show several pictures at once, over the time placed pictures (--item, on video tracks) play: --kind pip puts one placed picture in a small window over the main video, in the corner furthest from the main video's face (or --corner); split puts the main video and one placed picture side by side (stacked on a tall frame), the main video first; grid puts the main video and two or three placed pictures in three cells or a 2 x 2 grid; full puts them all back to full frame. Each picture fills its cell, cropped on its face where `faces` found one. A layout is transform values (crop, scale, position) on the pictures and on the main video under them, as one change; it's worked out for one target's frame (--target, the first target when left out), so it looks different in the other shape.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct LayoutCmd {
    /// Project folder.
    pub project: PathBuf,
    /// pip, split, grid or full.
    #[arg(long, value_enum)]
    pub kind: LayoutKind,
    /// A placed picture (its id, e.g. p12). Repeatable (a list in JSON): one for pip and split, two or three for grid.
    #[arg(long, required = true)]
    #[serde(deserialize_with = "one_or_many")]
    #[schemars(schema_with = "string_or_list")]
    pub item: Vec<String>,
    /// pip: auto (away from the main video's face), top-left, top-right, bottom-left or bottom-right.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub corner: Option<CornerChoice>,
    /// pip: the window's width, 15 to 60 percent of the frame.
    #[arg(long, default_value_t = 30.0)]
    #[serde(default = "d_pip_size")]
    pub size: f64,
    /// The target whose frame it's worked out for (16x9, 9x16, ...).
    #[arg(long)]
    #[serde(default)]
    pub target: Option<String>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for LayoutCmd {
    const NAME: &'static str = "layout";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        use crate::arrange::{self, Corner, Picture};
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let target = match &self.target {
            Some(name) => p.target(name)?.clone(),
            None => p
                .file
                .targets
                .first()
                .cloned()
                .ok_or_else(|| conflict("the project has no targets"))?,
        };
        let frame = (target.width, target.height);
        let fit = target.fit.as_str();
        let wanted = match self.kind {
            LayoutKind::Pip | LayoutKind::Split => 1..=1,
            LayoutKind::Grid => 2..=3,
            LayoutKind::Full => 1..=3,
        };
        if !wanted.contains(&self.item.len()) {
            return Err(invalid(match self.kind {
                LayoutKind::Grid => {
                    "a grid takes two or three --item (with the main video, three or four pictures)"
                }
                LayoutKind::Full => "give one to three --item",
                _ => "give one --item",
            }));
        }
        if !(15.0..=60.0).contains(&self.size) {
            return Err(invalid(
                "--size must be between 15 and 60 (percent of the frame's width)",
            ));
        }
        let picture = |media_id: &str, from: f64, to: f64, main: bool| -> Result<Picture> {
            let m = p.media(media_id)?;
            let (Some(w), Some(h)) = (m.info.width, m.info.height) else {
                return Err(invalid(format!("{} has no picture size", m.path)));
            };
            // Probe's size is already the picture as shown.
            let size = (w, h);
            let face = crate::faces::cached(&p, media_id).and_then(|f| f.main_face(from, to));
            Ok(Picture {
                size,
                face,
                framed_on_face: main,
            })
        };
        let mut items = Vec::new();
        for id in &self.item {
            let r = crate::timeline_ops::placed_now(&edit, &segs, id)?;
            let is_picture = r.placed.graphic.is_none()
                && p.media(&r.placed.media_id)
                    .is_ok_and(|m| m.kind != MediaKind::Audio);
            if !is_picture {
                return Err(invalid(format!(
                    "{id} isn't a placed video or still: layouts arrange pictures (a graphic has its own layout)"
                )));
            }
            let from = r.placed.src_in;
            let to = from + (r.out_end - r.out_start) * r.placed.speed;
            let pic = picture(&r.placed.media_id, from, to, false)?;
            items.push((r, pic));
        }
        let start = items
            .iter()
            .map(|(r, _)| r.out_start)
            .fold(f64::INFINITY, f64::min);
        let end = items.iter().map(|(r, _)| r.out_end).fold(0.0, f64::max);
        let mut main = Vec::new();
        for s in segs.iter().filter(|s| !s.freeze) {
            let (a, b) = (start.max(s.out_start), end.min(s.out_end));
            if b - a < 0.04 {
                continue;
            }
            let (x, y) = (s.src_at(a), s.src_at(b));
            let range = TimeRange {
                media_id: s.media_id.clone(),
                start: crate::util::round3(x.min(y)),
                end: crate::util::round3(x.max(y)),
            };
            let pic = picture(&s.media_id, range.start, range.end, fit == "fill")?;
            main.push((range, pic));
        }
        let mut steps = Vec::new();
        let names: Vec<String> = items.iter().map(|(r, _)| r.placed.id.clone()).collect();
        let what = match self.kind {
            LayoutKind::Full => {
                for (range, _) in &main {
                    steps.push(arrange::set(Some(range.clone()), None, None));
                }
                for (r, _) in &items {
                    steps.push(arrange::set(None, Some(r.placed.id.clone()), None));
                }
                format!(
                    "{} and the main video under it back to full frame",
                    names.join(", ")
                )
            }
            LayoutKind::Pip => {
                let (r, pic) = &items[0];
                let corner = match self.corner.unwrap_or(CornerChoice::Auto) {
                    CornerChoice::TopLeft => Corner::TopLeft,
                    CornerChoice::TopRight => Corner::TopRight,
                    CornerChoice::BottomLeft => Corner::BottomLeft,
                    CornerChoice::BottomRight => Corner::BottomRight,
                    CornerChoice::Auto => {
                        arrange::corner_away_from(main.iter().find_map(|(_, m)| {
                            m.face
                                .map(|f| crate::faces::in_frame(&f, m.size, frame, fit).centre())
                        }))
                    }
                };
                let aspect = arrange::content_aspect(pic, frame, fit);
                let cell = arrange::pip_cell(corner, self.size / 100.0, aspect, frame);
                steps.push(arrange::set(
                    None,
                    Some(r.placed.id.clone()),
                    Some(arrange::fill_cell(pic, cell, frame, fit)),
                ));
                let at = match corner {
                    Corner::TopLeft => "top left",
                    Corner::TopRight => "top right",
                    Corner::BottomLeft => "bottom left",
                    Corner::BottomRight => "bottom right",
                };
                format!("Picture-in-picture: {} in the {at}", names[0])
            }
            LayoutKind::Split | LayoutKind::Grid => {
                let cells = arrange::cells(items.len() + 1, frame);
                for (range, pic) in &main {
                    steps.push(arrange::set(
                        Some(range.clone()),
                        None,
                        Some(arrange::fill_cell(pic, cells[0], frame, fit)),
                    ));
                }
                for ((r, pic), cell) in items.iter().zip(&cells[1..]) {
                    steps.push(arrange::set(
                        None,
                        Some(r.placed.id.clone()),
                        Some(arrange::fill_cell(pic, *cell, frame, fit)),
                    ));
                }
                let kind = if self.kind == LayoutKind::Split {
                    "Split screen"
                } else {
                    "Grid"
                };
                format!("{kind}: the main video and {}", names.join(", "))
            }
        };
        let op = Operation::Steps {
            label: what.clone(),
            steps,
        };
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, json!({ "target": target.name }));
        }
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Punch in or zoom slowly on the main video. --at picks a piece (any time inside it): --kind punch scales it up for its whole length (default 112%), push zooms slowly in across it and pull slowly out (default 106%), reset puts its framing back (scale 100, centred, no keyframes). --jump-cuts instead punches in on every other shot between jump cuts (footage taken out between two moments of one take) and puts the shots between back to their framing, so a cut in the middle of talking reads as a change of framing. Zooms are made of `transform` values and keyframes, so they stay with their footage when the edit changes.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ZoomCmd {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the piece to zoom, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// punch, push, pull or reset (with --at).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub kind: Option<ZoomKind>,
    /// Punch in on every other shot between jump cuts, across the whole video.
    #[arg(long)]
    #[serde(default)]
    pub jump_cuts: bool,
    /// How far in, percent: 100 to 200 (punch 112, push and pull 106 when left out).
    #[arg(long)]
    #[serde(default)]
    pub amount: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ZoomCmd {
    const NAME: &'static str = "zoom";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let found: std::cell::RefCell<
            std::collections::HashMap<String, Option<crate::faces::Faces>>,
        > = Default::default();
        let focus: crate::zoom::Focus = &|media, from, to| {
            found
                .borrow_mut()
                .entry(media.to_string())
                .or_insert_with(|| crate::faces::cached(&p, media))
                .as_ref()
                .and_then(|f| f.main_face(from, to))
                .map(|f| f.centre())
        };
        let (op, what) = match (self.at, self.kind, self.jump_cuts) {
            (Some(at), Some(kind), false) => {
                let kind = match kind {
                    ZoomKind::Punch => crate::zoom::Kind::Punch,
                    ZoomKind::Push => crate::zoom::Kind::Push,
                    ZoomKind::Pull => crate::zoom::Kind::Pull,
                    ZoomKind::Reset => crate::zoom::Kind::Reset,
                };
                crate::zoom::piece_zoom(&p, &edit, &segs, at, kind, self.amount, focus)?
            }
            (None, None, true) => match crate::zoom::jump_cuts(&segs, self.amount, focus)? {
                Some((op, what, _)) => (op, what),
                None => {
                    return Err(not_found(
                        "there's no jump cut in the main video: no footage was taken out between two moments of one take",
                    ))
                }
            },
            _ => {
                return Err(invalid(
                    "give --at with --kind (punch, push, pull or reset), or --jump-cuts on its own",
                ))
            }
        };
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, json!({}));
        }
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Change the volume of a piece of the main video (--at, any time inside it) or of a sound placed on an audio track (--item), in dB from -60 to 12 (0 puts it back to as recorded), or a clip's own level wherever it plays (--media: added to each piece's volume; set it to match one voice or source to the others), and a placed sound's fades: --fade-in up from silence at its start, --fade-out down to silence where it stops playing (seconds; 0 removes one). Fades longer than the sound plays share that length. --duck makes a placed sound (music) dip that many dB while the main video's words play, easing down just before them and back up after; it follows the transcript through every cut (0 stops it).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Gain {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Change this placed sound instead (its id, e.g. p12).
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Or every clip on a track, as one change that one undo takes back: v1 or a1 (every piece of the main video) or another track's id (every item on it). Clips the change doesn't fit are left out. (`invalid_input` when none fit).
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// Or a clip's own level and channel, wherever it plays (its id, e.g. m1), with --db and/or --channel.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// With --media: left or right plays only that channel of a two-channel clip, on both speakers (a lav on one channel and the camera's mic on the other: `sound` says `differ`); both plays it as recorded.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub channel: Option<ChannelChoice>,
    /// Volume change in dB, -60 to 12 (0 is as recorded). Left out keeps it.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub db: Option<f64>,
    /// A placed sound fades up from silence over this many seconds at its start (0 for none).
    #[arg(long)]
    #[serde(default)]
    pub fade_in: Option<f64>,
    /// A placed sound fades down to silence over this many seconds before it stops playing (0 for none).
    #[arg(long)]
    #[serde(default)]
    pub fade_out: Option<f64>,
    /// A placed sound dips this many dB while the main video's words play, -40 to 0 (-12 suits music under talking; 0 stops it).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub duck: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Gain {
    const NAME: &'static str = "gain";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        if let Some(media) = &self.media {
            return self.clip(media, ctx);
        }
        if self.channel.is_some() {
            return Err(invalid("--channel is for a clip: give --media"));
        }
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let targets = piece_ops::targets(&edit, &segs, self.at, &self.item, &self.track)?;
        let made = piece_ops::each(&targets, |t| {
            piece_ops::gain(
                &p,
                &segs,
                t,
                self.db,
                (self.fade_in, self.fade_out),
                self.duck,
            )
        })?;
        let (op, what) = on_track(made, &self.track, |n, track| match (self.db, self.duck) {
            (Some(db), _) => format!("Set the volume of {n} clips on {track} to {db:+.1} dB"),
            (None, Some(d)) if d < 0.0 => {
                format!("Dip {n} sounds on {track} {d:.0} dB under speech")
            }
            (None, Some(_)) => format!("Stop {n} sounds on {track} dipping under speech"),
            (None, None) => format!("Faded {n} sounds on {track}"),
        });
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, json!({}));
        }
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

impl Gain {
    fn clip(&self, media: &str, ctx: &Ctx) -> Result<Value> {
        if self.at.is_some() || self.item.is_some() || self.track.is_some() {
            return Err(invalid(
                "give --media, --at, --item or --track, only one of them",
            ));
        }
        if self.fade_in.is_some() || self.fade_out.is_some() || self.duck.is_some() {
            return Err(invalid(
                "fades and --duck are for sound placed on a sound track (--item)",
            ));
        }
        if self.db.is_none() && self.channel.is_none() {
            return Err(invalid("give --db (the clip's level) or --channel"));
        }
        if let Some(db) = self.db {
            if !db.is_finite() || !(-60.0..=12.0).contains(&db) {
                return Err(invalid("--db must be between -60 and 12"));
            }
        }
        let p = Project::open(&self.project)?;
        let item = p.media(media)?;
        if item.kind == MediaKind::Image || !item.info.has_audio {
            return Err(invalid(format!("{media} has no sound")));
        }
        let edit = p.edit()?;
        let current = edit.clip_sound.iter().find(|c| c.media_id == item.id);
        let channel = match self.channel {
            Some(ChannelChoice::Both) => None,
            Some(c) => {
                if item.info.channels.unwrap_or(1) < 2 {
                    return Err(invalid(format!(
                        "{media} has one channel: there's no other to choose"
                    )));
                }
                Some(
                    if c == ChannelChoice::Left {
                        "left"
                    } else {
                        "right"
                    }
                    .to_string(),
                )
            }
            None => current.and_then(|c| c.channel.clone()),
        };
        let level_db = round3(self.db.unwrap_or(current.map_or(0.0, |c| c.level_db)));
        let op = Operation::SetClipSound {
            media_id: item.id.clone(),
            level_db,
            channel: channel.clone(),
        };
        let (what, _) = edit::summarize(&op);
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, json!({}));
        }
        // Take the channel first, so a failure records nothing and the
        // preview is ready.
        if channel.is_some() {
            let t = crate::voice::Treatment {
                media_id: item.id.clone(),
                clean: crate::voice::clean_of(&edit, &item.id).cloned(),
                channel,
            };
            let progress = |text: &str| ctx.say(text);
            crate::voice::ensure(&ctx.tools, &p, &t, &progress)?;
        }
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let reason = self.reason.clone().unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

fn d_freeze_seconds() -> f64 {
    2.0
}

/// Hold the frame showing at --at for --seconds (0.1 to 10, default 2): a still of it goes into the main video there, with silence, and everything after moves later. It stays with that moment when the edit changes. --at inside a freeze frame changes its length. Answers with the video's length before and after.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct FreezeCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The moment to freeze, in seconds of the finished video. Not on a piece that plays backwards.
    #[arg(long, allow_hyphen_values = true)]
    pub at: f64,
    /// How long to hold it, 0.1 to 10 seconds.
    #[arg(long, default_value_t = 2.0, allow_hyphen_values = true)]
    #[serde(default = "d_freeze_seconds")]
    pub seconds: f64,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change and the length before and after without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for FreezeCmd {
    const NAME: &'static str = "freeze";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let (op, what) = piece_ops::freeze(&p, &edit, &segs, self.at, self.seconds)?;
        let before = render::snapped_duration(&p, &edit);
        let after = render::snapped_duration(&p, &piece_ops::preview(&edit, &op));
        let lengths = json!({ "before_seconds": before, "after_seconds": after });
        if self.dry_run {
            return piece_ops::dry_run(&p, &edit, &op, lengths);
        }
        let reason = self.reason.unwrap_or(what);
        let mut result = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        result["before_seconds"] = json!(before);
        result["after_seconds"] = json!(after);
        Ok(result)
    }
}

/// Add, change or remove the transition on the cut of the main video nearest to --at: "dissolve" (the default), "black" or "white" (a dip to that colour; "dip" also means black), "wipe" or "push" (the next picture comes in from the left), or "none" to remove it. 0.1–2 s long (default 0.5), centred on the cut. A dissolve, wipe or push borrows half its length from the footage cut away on each side, so the video's length doesn't change; where there isn't enough it's shortened (the output says `seconds_used` and `shortened_because`), and with none at all it dips to black. `result.cuts` counts the cuts changed.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct TransitionCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "add" (the default) or "remove" (the same as --kind none).
    #[arg(value_enum)]
    #[serde(default)]
    pub action: Option<TransitionAction>,
    /// A time near the cut, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or every cut of the main video, as one change: --track v1 (a1 works too). Cuts that already have that transition are left as they are (`conflict` when all have it); with remove, every cut that has one.
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// "dissolve" (the default), "black", "white", "wipe", "push" or "none".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub kind: Option<TransitionKind>,
    /// Length in seconds (`--seconds` works too); the app offers 0.25, 0.5 and 1.
    #[arg(long, alias = "seconds")]
    #[serde(default, alias = "seconds")]
    pub duration: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for TransitionCmd {
    const NAME: &'static str = "transition";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let joins: Vec<usize> = cut_joins(&segs)
            .into_iter()
            .filter(|&i| edit::gap_before(&segs, i) <= 1e-6)
            .collect();
        let fps = render::choose_fps(&p, &edit);
        let point = |i: usize| SourcePoint {
            media_id: segs[i].media_id.clone(),
            time: segs[i].src_start,
        };
        let on_cut =
            |i: usize| edit::transition_at(&edit, &segs[i].media_id, segs[i].src_start, fps);
        let has = |i: usize| on_cut(i).is_some();
        let kind = self.kind.unwrap_or(TransitionKind::Dissolve);
        let remove = self.action == Some(TransitionAction::Remove) || kind == TransitionKind::None;
        let duration = self.duration.unwrap_or(0.5);
        if !remove && (!duration.is_finite() || !(0.1..=2.0).contains(&duration)) {
            return Err(invalid("--duration must be between 0.1 and 2 seconds"));
        }
        let kind = kind.name().to_string();
        let name = edit::transition_name(&kind);
        let candidates: Vec<usize> = if remove {
            joins.iter().copied().filter(|&i| has(i)).collect()
        } else {
            joins.clone()
        };
        let cuts: Vec<usize> = match (self.at, &self.track) {
            (Some(at), None) => {
                check_finite("at", at)?;
                let nearest = candidates.iter().copied().min_by(|&a, &b| {
                    (segs[a].out_start - at)
                        .abs()
                        .total_cmp(&(segs[b].out_start - at).abs())
                });
                nearest.into_iter().collect()
            }
            (None, Some(t)) => {
                let t = t.to_lowercase();
                if t != "v1" && t != "a1" {
                    return Err(invalid(
                        "transitions go on the main video's cuts: give --track v1",
                    ));
                }
                candidates
            }
            _ => {
                return Err(invalid(
                    "give --at (a time near the cut) or --track v1 (every cut), one of them",
                ))
            }
        };
        if cuts.is_empty() {
            return Err(if remove {
                not_found("there's no transition to remove")
            } else {
                conflict("the main video has no cuts yet: a transition goes where two pieces meet")
            });
        }
        let make = |i: usize| -> Result<(Operation, String)> {
            if remove {
                let found = on_cut(i).map(|t| t.at.clone()).unwrap_or_else(|| point(i));
                return Ok((
                    Operation::RemoveTransition { at: found },
                    format!("Removed the transition at {}", clock(segs[i].out_start)),
                ));
            }
            let same = on_cut(i).is_some_and(|t| {
                let stored = if t.kind == "dip" {
                    "black"
                } else {
                    t.kind.as_str()
                };
                stored == kind && (t.duration - duration).abs() < 0.0005
            });
            if same {
                return Err(conflict(format!(
                    "the cut at {} already has a {} s {name}",
                    clock(segs[i].out_start),
                    round3(duration)
                )));
            }
            let verb = if has(i) {
                "Replaced the transition with"
            } else {
                "Added"
            };
            Ok((
                Operation::AddTransition {
                    at: point(i),
                    kind: kind.clone(),
                    duration: round3(duration),
                },
                format!(
                    "{verb} a {} s {name} at {}",
                    round3(duration),
                    clock(segs[i].out_start)
                ),
            ))
        };
        let (made, changed): (Vec<_>, Vec<usize>) = piece_ops::each(&cuts, |&i| Ok((make(i)?, i)))?
            .into_iter()
            .unzip();
        let (op, what) = on_track(made, &self.track, |n, _| {
            if remove {
                format!("Removed the transitions at {n} cuts")
            } else {
                format!("Put a {} s {name} on {n} cuts", round3(duration))
            }
        });
        let mut preview = edit.clone();
        edit::apply_operation(&mut preview, "preview", &op);
        let fit = crate::join::picture_joins(&preview, &segs, fps, |id| {
            p.media(id).ok().map(|m| m.info.duration)
        })
        .get(changed[0])
        .cloned();
        let reason = self.reason.unwrap_or(what);
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        out["seconds_used"] = json!(fit.as_ref().map_or(0.0, |f| round3(f.used)));
        out["shortened_because"] = json!(fit.and_then(|f| f.shortened_because));
        out["cuts"] = json!(changed.len());
        Ok(out)
    }
}

/// Add or remove a marker: a labelled moment of the main video that moves with its words. "add" takes --at (seconds of the finished video) or --word, and --label; "remove" takes --id; "clear" removes every marker in one change.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct MarkerCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "add", "remove" or "clear".
    #[arg(value_enum)]
    pub action: MarkerAction,
    /// Where, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or on a word, e.g. m1.w12.
    #[arg(long)]
    #[serde(default)]
    pub word: Option<String>,
    /// What the marker says.
    #[arg(long)]
    #[serde(default)]
    pub label: Option<String>,
    /// For remove: the marker's id.
    #[arg(long)]
    #[serde(default)]
    pub id: Option<String>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for MarkerCmd {
    const NAME: &'static str = "marker";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let (op, what) = match self.action {
            MarkerAction::Add => {
                if self.at.is_none() && self.word.is_none() {
                    return Err(invalid("give --at or --word"));
                }
                let at = anchor_for(&p, &segs, &self.word, self.at)?;
                let label = self
                    .label
                    .clone()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| format!("Marker {}", edit.markers.len() + 1));
                let when = layout::out_time(&segs, &at).unwrap_or(0.0);
                (
                    Operation::AddMarker {
                        at,
                        label: label.clone(),
                    },
                    format!("Added marker \"{label}\" at {}", clock(when)),
                )
            }
            MarkerAction::Remove => {
                let id = self.id.clone().ok_or_else(|| invalid("give --id"))?;
                let m = edit
                    .markers
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or_else(|| not_found(format!("no marker has the id {id}")))?;
                (
                    Operation::RemoveMarker { id: id.clone() },
                    format!("Removed marker \"{}\"", m.label),
                )
            }
            MarkerAction::Clear => {
                if edit.markers.is_empty() {
                    return Err(conflict("there are no markers to clear"));
                }
                let n = edit.markers.len();
                let steps = edit
                    .markers
                    .iter()
                    .map(|m| Operation::RemoveMarker { id: m.id.clone() })
                    .collect();
                (
                    as_one("Clear markers", steps),
                    format!("Cleared {n} marker{}", if n == 1 { "" } else { "s" }),
                )
            }
        };
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)
    }
}

/// Switch one side of the main video off or back on: --side sound silences the voice but keeps the picture (a cough over a good shot); --side picture blanks the picture but keeps the voice; --side both disables the whole clip in place (enable it again with --off false). Give --at (a whole piece) or --media with --from and --to (source seconds). --off false brings it back.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct SideCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "sound", "picture" or "both" (disables or enables the whole clip in place).
    #[arg(long, value_enum)]
    pub side: SideChoice,
    /// A time inside the piece, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or a clip id with --from and --to.
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// With --media: where the stretch starts, in seconds of that clip's file.
    #[arg(long)]
    #[serde(default)]
    pub from: Option<f64>,
    /// With --media: where the stretch ends, in seconds of that clip's file.
    #[arg(long)]
    #[serde(default)]
    pub to: Option<f64>,
    /// true switches it off (the default), false brings it back.
    #[arg(long)]
    #[serde(default)]
    pub off: Option<bool>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for SideCmd {
    const NAME: &'static str = "side";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        use crate::model::Side;
        // "both" switches the whole clip off in place (enable/disable).
        let sides: Vec<Side> = match self.side {
            SideChoice::Sound => vec![Side::Sound],
            SideChoice::Picture => vec![Side::Picture],
            SideChoice::Both => vec![Side::Picture, Side::Sound],
        };
        let off = self.off.unwrap_or(true);
        let mut shown_at: Option<(f64, f64)> = None;
        let range = if let Some(at) = self.at {
            let s = &segs[piece_at(&segs, at)?];
            shown_at = Some((s.out_start, s.out_end));
            TimeRange {
                media_id: s.media_id.clone(),
                start: s.src_start,
                end: s.src_end,
            }
        } else {
            let (Some(media), Some(from), Some(to)) = (self.media.clone(), self.from, self.to)
            else {
                return Err(invalid("give --at, or --media with --from and --to"));
            };
            p.media(&media)?;
            if !(from.is_finite() && to.is_finite()) || to <= from || from < 0.0 {
                return Err(invalid(
                    "--from must be before --to, both 0 seconds or more",
                ));
            }
            TimeRange {
                media_id: media,
                start: round3(from),
                end: round3(to),
            }
        };
        let name = file_name(&p.media(&range.media_id)?.path);
        let span = match shown_at {
            Some((a, b)) => format!("{name} from {} to {}", clock(a), clock(b)),
            None => format!(
                "{name} from {} to {} of the file",
                clock(range.start),
                clock(range.end)
            ),
        };
        let what = match (sides.as_slice(), off) {
            ([Side::Sound], true) => format!("Silenced {span}"),
            ([Side::Sound], false) => format!("Brought back the sound of {span}"),
            ([Side::Picture], true) => format!("Blanked the picture of {span}"),
            ([Side::Picture], false) => format!("Brought back the picture of {span}"),
            (_, true) => format!("Disabled {span}"),
            (_, false) => format!("Enabled {span}"),
        };
        let reason = self.reason.unwrap_or(what);
        let steps = sides
            .into_iter()
            .map(|side| Operation::SetSide {
                side,
                ranges: vec![range.clone()],
                off,
            })
            .collect();
        propose_maybe_apply(
            ctx,
            &mut p,
            &reason,
            as_one(if off { "Disable" } else { "Enable" }, steps),
            self.apply,
        )
    }
}

/// Close the gaps between the items on a track: each item after the first moves up to where the one before it ends. On the main video (--track v1) it closes the gaps that `delete --gap true` left, so what follows moves up.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct CloseGaps {
    /// Project folder.
    pub project: PathBuf,
    /// The track, e.g. v1 (the main video's gaps), v2 or a2.
    #[arg(long)]
    pub track: String,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for CloseGaps {
    const NAME: &'static str = "close-gaps";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let track = edit
            .tracks
            .iter()
            .find(|t| t.id == self.track)
            .ok_or_else(|| not_found(format!("there's no track {}", self.track.to_uppercase())))?;
        if track.id == "v1" || track.id == "a1" {
            // The main video's gaps: footage deleted leaving black and silence.
            let ranges: Vec<TimeRange> = edit
                .removed
                .iter()
                .filter(|r| r.gap)
                .map(|r| TimeRange {
                    media_id: r.media_id.clone(),
                    start: r.start,
                    end: r.end,
                })
                .collect();
            if !edit::has_main_gaps(&edit) {
                return Err(conflict("there are no gaps in the main video"));
            }
            let n = (0..segs.len())
                .filter(|&i| edit::gap_before(&segs, i) > 1e-6)
                .count()
                .max(1);
            let what = format!(
                "Closed {n} gap{} in the main video",
                if n == 1 { "" } else { "s" }
            );
            let reason = self.reason.unwrap_or(what);
            return propose_maybe_apply(
                ctx,
                &mut p,
                &reason,
                Operation::CloseGap { ranges },
                self.apply,
            );
        }
        if track.is_main() {
            return Err(invalid(format!(
                "{} has no gaps of its own: close the main video's gaps with --track v1",
                track.id.to_uppercase()
            )));
        }
        let (shown, _) = layout::resolve(&edit, &segs);
        let mut items: Vec<&layout::Resolved> = shown
            .iter()
            .filter(|r| r.placed.track == track.id)
            .collect();
        items.sort_by(|a, b| a.out_start.total_cmp(&b.out_start));
        let mut steps = Vec::new();
        let mut end = match items.first() {
            Some(first) => first.out_end,
            None => return Err(conflict(format!("{} is empty", track.id.to_uppercase()))),
        };
        for r in items.iter().skip(1) {
            if r.out_start > end + 0.02 {
                if let Some(at) = layout::source_at(&segs, end) {
                    steps.push(Operation::MovePlaced {
                        id: r.placed.id.clone(),
                        track: track.id.clone(),
                        new_track: false,
                        at,
                    });
                }
                end += r.out_end - r.out_start;
            } else {
                end = r.out_end;
            }
        }
        if steps.is_empty() {
            return Err(conflict(format!(
                "there are no gaps between the items on {}",
                track.id.to_uppercase()
            )));
        }
        let what = format!(
            "Closed {} gap{} on {}",
            steps.len(),
            if steps.len() == 1 { "" } else { "s" },
            track.id.to_uppercase()
        );
        let reason = self.reason.unwrap_or(what);
        propose_maybe_apply(
            ctx,
            &mut p,
            &reason,
            as_one("Close gaps", steps),
            self.apply,
        )
    }
}

/// Make the sound at the cut of the main video nearest to --at straight (as cut), a J cut (the next clip's sound starts --seconds early, under the end of the picture before) or an L cut (the sound before carries on --seconds under the next picture). It borrows footage cut away next to the cut, so nothing changes length; where there isn't enough it's shortened (the output says `seconds_used` and `shortened_because`).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct AudioCut {
    /// Project folder.
    pub project: PathBuf,
    /// A time near the cut, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    pub at: f64,
    /// "straight", "j" or "l".
    #[arg(long, value_enum)]
    pub kind: AudioCutKind,
    /// How far the sound leads or trails the picture: 0.1 to 1.5 s (default 0.5).
    #[arg(long)]
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for AudioCut {
    const NAME: &'static str = "audio-cut";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let fps = render::choose_fps(&p, &edit);
        check_finite("at", self.at)?;
        let seconds = self.seconds.unwrap_or(0.5);
        if !seconds.is_finite() || !(0.1..=1.5).contains(&seconds) {
            return Err(invalid("--seconds must be between 0.1 and 1.5"));
        }
        let i = main_edits::nearest_cut(&segs, self.at).ok_or_else(|| {
            not_found("the main video has no cut there: the sound joins where two pieces meet")
        })?;
        let (prev, next) = (&segs[i - 1], &segs[i]);
        let kind = match self.kind {
            AudioCutKind::Straight => "straight",
            AudioCutKind::J => "j",
            AudioCutKind::L => "l",
        };
        let current = crate::join::audio_join_at(&edit, prev, next, fps);
        if kind == "straight" && current.is_none() {
            return Err(conflict(format!(
                "the sound at the cut at {} is already straight",
                clock(next.out_start)
            )));
        }
        let op = Operation::SetAudioJoin {
            from: SourcePoint {
                media_id: prev.media_id.clone(),
                time: prev.src_end,
            },
            to: SourcePoint {
                media_id: next.media_id.clone(),
                time: next.src_start,
            },
            kind: kind.to_string(),
            seconds: if kind == "straight" {
                0.0
            } else {
                round3(seconds)
            },
        };
        let when = clock(next.out_start);
        let what = match kind {
            "j" => format!(
                "J cut at {when}: the next sound starts {} s early",
                round3(seconds)
            ),
            "l" => format!(
                "L cut at {when}: the sound carries on {} s",
                round3(seconds)
            ),
            _ => format!("Straight cut for the sound at {when}"),
        };
        let mut preview = edit.clone();
        edit::apply_operation(&mut preview, "preview", &op);
        let length = |id: &str| p.media(id).ok().map(|m| m.info.duration);
        let joins = render::joins(&preview, &segs, fps, length);
        let sound = crate::join::sound(&preview, &segs, &joins, fps, 0.0, length, |id| {
            p.media(id).is_ok_and(|m| m.info.has_audio)
        });
        let fit = sound.cuts.get(i).cloned().unwrap_or_default();
        let reason = self.reason.unwrap_or(what);
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        out["seconds_used"] = json!(round3(fit.seconds));
        out["shortened_because"] = json!(fit.shortened_because);
        Ok(out)
    }
}

/// Set how the main video's sound joins at every cut: --crossfade-frames N (0 to 12) crossfades it over N frames, half borrowed from the footage cut away on each side; --no-crossfade (or 0) leaves a very short fade on each side instead. New projects start at 2 frames; projects made before crossfades existed start with none. --room-tone on (the default) fills the holes an edit leaves in a clip's room (a gap, a freeze frame, a stretch with its sound silenced) with that clip's room tone, taken from its own pauses between words (it needs a transcript and an audible room); off leaves them silent. `result.audio_settings`: {crossfade_frames, room_tone}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct AudioCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Crossfade length in frames, 0 to 12.
    #[arg(long)]
    #[serde(default)]
    pub crossfade_frames: Option<u32>,
    /// No crossfade (the same as --crossfade-frames 0).
    #[arg(long)]
    #[serde(default)]
    pub no_crossfade: bool,
    /// on fills holes in a clip's room with its room tone; off leaves them silent.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub room_tone: Option<OnOff>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for AudioCmd {
    const NAME: &'static str = "audio";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        if let Some(choice) = self.room_tone {
            if self.crossfade_frames.is_some() || self.no_crossfade {
                return Err(invalid(
                    "give --room-tone on its own, as a change of its own",
                ));
            }
            let on = choice == OnOff::On;
            let edit = p.edit()?;
            if edit.audio.room_tone_off != on {
                return Err(conflict(format!(
                    "holes in the room are already {}",
                    if on {
                        "filled with room tone"
                    } else {
                        "left silent"
                    }
                )));
            }
            let op = Operation::SetRoomTone { on };
            let reason = self.reason.unwrap_or_else(|| edit::summarize(&op).0);
            let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
            out["audio_settings"] = json!({ "room_tone": !p.edit()?.audio.room_tone_off });
            return Ok(out);
        }
        let frames = match (self.crossfade_frames, self.no_crossfade) {
            (Some(_), true) => {
                return Err(invalid(
                    "give --crossfade-frames or --no-crossfade, not both",
                ))
            }
            (Some(n), false) if n <= 12 => n,
            (Some(_), false) => return Err(invalid("--crossfade-frames must be 0 to 12")),
            (None, true) => 0,
            (None, false) => {
                return Err(invalid(
                    "give --crossfade-frames <0 to 12>, --no-crossfade or --room-tone on|off",
                ))
            }
        };
        let edit = p.edit()?;
        if edit.audio.crossfade_frames == Some(frames) {
            return Err(conflict(format!(
                "the sound already crossfades {frames} frames at every cut"
            )));
        }
        let op = Operation::SetAudio {
            crossfade_frames: frames,
        };
        let what = edit::summarize(&op).0;
        let reason = self.reason.unwrap_or(what);
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        let edit = p.edit()?;
        out["audio_settings"] =
            json!({ "crossfade_frames": crate::join::crossfade_frames(&p, &edit) });
        Ok(out)
    }
}

/// Delete from the timeline: the main-video piece playing at --at, an output range of the main video (--from and --to, seconds of the finished video), or something placed (--item). --gap true leaves black and silence of the same length (Delete); --gap false closes it up (Shift+Delete). Left out, the main video closes up (as `cut` does) and a placed item leaves its space (as `unplace` does). Footage spliced in by `replace` or `insert` is taken out whole by --at; a range takes out the part of it the range covers. --at inside a gap of the main video closes that gap; a range closes the gaps wholly inside it (one it cuts into is refused: a gap closes whole).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Delete {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece to delete (or inside a gap, to close it; `conflict` with --gap true), in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or a placed item's id, e.g. p12.
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Or where an output range of the main video starts, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub from: Option<f64>,
    /// With --from: where the range ends.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub to: Option<f64>,
    /// true leaves a gap of the same length, false closes it up.
    #[arg(long)]
    #[serde(default)]
    pub gap: Option<bool>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show what would be deleted and the new length, without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Delete {
    const NAME: &'static str = "delete";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let fps = render::choose_fps(&p, &edit);
        let places = [
            self.at.is_some(),
            self.item.is_some(),
            self.from.is_some() || self.to.is_some(),
        ];
        if places.iter().filter(|x| **x).count() != 1 {
            return Err(invalid("give one place: --at, --item, or --from with --to"));
        }
        let (op, what, seconds) = if let Some(id) = &self.item {
            let r = placed_now(&edit, &segs, id)?;
            let name = crate::graphics::item_name(&p, &r.placed)?;
            let seconds = round3(r.out_end - r.out_start);
            let track = r.placed.track.to_uppercase();
            if self.gap.unwrap_or(true) {
                (
                    Operation::Unplace { id: id.clone() },
                    format!("Deleted {name} from {track}"),
                    seconds,
                )
            } else {
                let mut steps = vec![Operation::Unplace { id: id.clone() }];
                steps.extend(shift_after(
                    &edit,
                    &segs,
                    &r.placed.track,
                    id,
                    r.out_end,
                    -seconds,
                ));
                (
                    as_one("Delete and close the gap", steps),
                    format!("Deleted {name} from {track} and closed the gap"),
                    seconds,
                )
            }
        } else {
            let gap = self.gap.unwrap_or(false);
            let gaps = main_edits::gaps(&edit, &segs);
            let (from, to) = match (self.at, self.from, self.to) {
                (Some(at), _, _) => match piece_at(&segs, at) {
                    Ok(i) => (segs[i].out_start, segs[i].out_end),
                    Err(e) => gaps
                        .iter()
                        .find(|g| at >= g.0 - 1e-6 && at < g.1 - 1e-6)
                        .map(|g| (g.0, g.1))
                        .ok_or(e)?,
                },
                (None, Some(a), Some(b)) => (a, b),
                _ => return Err(invalid("give --from with --to")),
            };
            // Gaps inside the range close up with it; leaving a gap, they
            // stay as they are. A gap can only close whole.
            let inside = |g: &&(f64, f64, Vec<TimeRange>)| g.0 >= from - 1e-3 && g.1 <= to + 1e-3;
            let closing: Vec<&(f64, f64, Vec<TimeRange>)> = gaps.iter().filter(inside).collect();
            let pieces = segs
                .iter()
                .any(|s| s.out_end > from + 1e-6 && s.out_start < to - 1e-6);
            if gap && !pieces && !closing.is_empty() {
                return Err(conflict(
                    "that's a gap already: delete it without --gap true to close it up",
                ));
            }
            if !gap {
                if let Some(g) = gaps
                    .iter()
                    .find(|g| g.1 > from + 1e-3 && g.0 < to - 1e-3 && !inside(g))
                {
                    return Err(invalid(format!(
                        "that range cuts into the gap from {} to {}: a gap closes whole (delete --at {})",
                        clock(g.0),
                        clock(g.1),
                        round3((g.0 + g.1) / 2.0)
                    )));
                }
            }
            let (ranges, inserts) = if pieces || closing.is_empty() || gap {
                main_edits::covered(&edit, &segs, from, to, fps)?
            } else {
                (Vec::new(), Vec::new())
            };
            let closing: Vec<&(f64, f64, Vec<TimeRange>)> = if gap { Vec::new() } else { closing };
            let mut seconds = main_edits::output_seconds(&segs, &ranges)
                + closing.iter().map(|g| g.1 - g.0).sum::<f64>();
            for id in &inserts {
                seconds += segs
                    .iter()
                    .filter(|s| main_edits::insert_of(&edit, s, fps).is_some_and(|i| &i.id == id))
                    .map(|s| s.out_len())
                    .sum::<f64>();
            }
            let seconds = round3(seconds);
            let mut steps: Vec<Operation> = inserts
                .iter()
                .map(|id| Operation::RemoveInsert { id: id.clone() })
                .collect();
            let only_gaps = ranges.is_empty() && inserts.is_empty();
            if !ranges.is_empty() {
                steps.push(if gap {
                    Operation::RemoveWithGap { ranges }
                } else {
                    Operation::RemoveRanges {
                        ranges,
                        label: "manual".into(),
                    }
                });
            }
            if !closing.is_empty() {
                steps.push(Operation::CloseGap {
                    ranges: closing.iter().flat_map(|g| g.2.clone()).collect(),
                });
            }
            let span = format!("{} to {}", clock(from.max(0.0)), clock(to));
            let what = if gap {
                format!("Deleted {span} and left a gap")
            } else if only_gaps {
                format!("Closed the gap from {span}")
            } else {
                format!("Deleted {span}")
            };
            (as_one("Delete", steps), what, seconds)
        };
        if self.dry_run {
            edit::check_unlocked(&edit, &op)?;
            let mut preview = edit.clone();
            edit::apply_operation(&mut preview, "preview", &op);
            return Ok(json!({
                "dry_run": true,
                "operation": op,
                "summary": what,
                "seconds_removed": seconds,
                "planned_duration": render::snapped_duration(&p, &preview),
            }));
        }
        let reason = self.reason.unwrap_or(what);
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        out["seconds_removed"] = json!(seconds);
        Ok(out)
    }
}

fn footage_from(
    p: &Project,
    fps: u32,
    words: &Option<String>,
    media: &Option<String>,
    from: Option<f64>,
    to: Option<f64>,
) -> Result<(String, f64, f64, String)> {
    let (range, words_said) = match (words, media, from, to) {
        (Some(spec), None, None, None) => words_to_range(p, spec)?,
        (None, Some(m), Some(a), Some(b)) => (
            TimeRange {
                media_id: m.clone(),
                start: a,
                end: b,
            },
            String::new(),
        ),
        _ => {
            return Err(invalid(
                "give --with-words m3.w40..m3.w48, or --with-media m3 --with-from <s> --with-to <s> (seconds of that file)",
            ))
        }
    };
    let item = p.media(&range.media_id)?;
    let (a, b) = main_edits::check_footage(item, range.start, range.end, fps)?;
    let name = file_name(&item.path);
    let what = if words_said.is_empty() {
        format!("{name} {}–{}", clock(a), clock(b))
    } else {
        format!("{name} (\"{words_said}\")")
    };
    Ok((range.media_id, a, b, what))
}

/// Swap a stretch of the main video for other footage, as one change ("Swapped to take 3"): the piece playing at --at, or an output range (--from and --to, seconds of the finished video), replaced by --with-words m3.w40..m3.w48 or --with-media m3 --with-from <s> --with-to <s> (seconds of that file). The new footage plays where the old started.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct Replace {
    /// Project folder.
    pub project: PathBuf,
    /// A time inside the main-video piece to replace, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// Or where an output range to replace starts, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub from: Option<f64>,
    /// With --from: where it ends.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub to: Option<f64>,
    /// The new footage as word ids, e.g. m3.w40..m3.w48.
    #[arg(long)]
    #[serde(default)]
    pub with_words: Option<String>,
    /// Or the new footage's clip id, e.g. m3, with --with-from and --with-to (a video, not a still or sound).
    #[arg(long)]
    #[serde(default)]
    pub with_media: Option<String>,
    /// Where the new footage starts, in seconds of its file.
    #[arg(long)]
    #[serde(default)]
    pub with_from: Option<f64>,
    /// Where the new footage ends, in seconds of its file.
    #[arg(long)]
    #[serde(default)]
    pub with_to: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change and the new length, without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for Replace {
    const NAME: &'static str = "replace";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let fps = render::choose_fps(&p, &edit);
        let (from, to) = match (self.at, self.from, self.to) {
            (Some(at), None, None) => {
                let s = &segs[piece_at(&segs, at)?];
                (s.out_start, s.out_end)
            }
            (None, Some(a), Some(b)) => (a, b),
            _ => {
                return Err(invalid(
                    "give --at, or --from with --to (seconds of the finished video)",
                ))
            }
        };
        let (media_id, start, end, what) = footage_from(
            &p,
            fps,
            &self.with_words,
            &self.with_media,
            self.with_from,
            self.with_to,
        )?;
        let (remove, remove_inserts) = main_edits::covered(&edit, &segs, from, to, fps)?;
        // The new footage starts where the old did.
        let at = main_edits::anchor_at(&edit, &segs, from.max(0.0), fps)?;
        let op = Operation::ReplaceRange {
            remove,
            remove_inserts,
            insert: Splice {
                at,
                media_id,
                start,
                end,
            },
        };
        let what = format!(
            "Swapped {} to {} for {what}",
            clock(from.max(0.0)),
            clock(to)
        );
        let change = Structural {
            reason: self.reason,
            apply: self.apply,
            dry_run: self.dry_run,
        };
        change.propose(ctx, &mut p, &edit, op, what)
    }
}

/// Splice footage into the main video at --at (seconds of the finished video), moving what follows later: --with-words m3.w40..m3.w48, or --with-media m3 --with-from <s> --with-to <s> (seconds of that file). It stays with the moment it was put at when the edit around it changes.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct InsertCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Where it goes, in seconds of the finished video.
    #[arg(long, allow_hyphen_values = true)]
    pub at: f64,
    /// The footage as word ids, e.g. m3.w40..m3.w48.
    #[arg(long)]
    #[serde(default)]
    pub with_words: Option<String>,
    /// Or its clip id, e.g. m3, with --with-from and --with-to (a video, not a still or sound).
    #[arg(long)]
    #[serde(default)]
    pub with_media: Option<String>,
    /// Where the footage starts, in seconds of its file.
    #[arg(long)]
    #[serde(default)]
    pub with_from: Option<f64>,
    /// Where the footage ends, in seconds of its file.
    #[arg(long)]
    #[serde(default)]
    pub with_to: Option<f64>,
    /// Why this change helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show the change and the new length, without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for InsertCmd {
    const NAME: &'static str = "insert";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let fps = render::choose_fps(&p, &edit);
        check_finite("at", self.at)?;
        let (media_id, start, end, what) = footage_from(
            &p,
            fps,
            &self.with_words,
            &self.with_media,
            self.with_from,
            self.with_to,
        )?;
        let at = main_edits::anchor_at(&edit, &segs, self.at, fps)?;
        let op = Operation::Insert {
            insert: Splice {
                at,
                media_id,
                start,
                end,
            },
        };
        let what = format!("Inserted {what} at {}", clock(self.at));
        let change = Structural {
            reason: self.reason,
            apply: self.apply,
            dry_run: self.dry_run,
        };
        change.propose(ctx, &mut p, &edit, op, what)
    }
}

struct Structural {
    reason: Option<String>,
    apply: bool,
    dry_run: bool,
}

impl Structural {
    fn propose(
        self,
        ctx: &Ctx,
        p: &mut Project,
        edit: &Edit,
        op: Operation,
        what: String,
    ) -> Result<Value> {
        let fps = render::choose_fps(p, edit);
        let segs = render::segments(p, edit);
        let removed = match &op {
            Operation::ReplaceRange {
                remove,
                remove_inserts,
                ..
            } => {
                let spliced: f64 = segs
                    .iter()
                    .filter(|s| {
                        main_edits::insert_of(edit, s, fps)
                            .is_some_and(|i| remove_inserts.contains(&i.id))
                    })
                    .map(|s| s.out_len())
                    .sum();
                round3(main_edits::output_seconds(&segs, remove) + spliced)
            }
            _ => 0.0,
        };
        let before = render::snapped_duration(p, edit);
        let mut preview = edit.clone();
        edit::apply_operation(&mut preview, "preview", &op);
        let after = render::snapped_duration(p, &preview);
        let added = round3(after - before + removed);
        if self.dry_run {
            edit::check_unlocked(edit, &op)?;
            return Ok(json!({
                "dry_run": true,
                "operation": op,
                "summary": what,
                "seconds_removed": removed,
                "seconds_added": added,
                "planned_duration": after,
            }));
        }
        let reason = self.reason.unwrap_or(what);
        let mut out = propose_maybe_apply(ctx, p, &reason, op, self.apply)?;
        out["seconds_removed"] = json!(removed);
        out["seconds_added"] = json!(added);
        Ok(out)
    }
}

/// Versions of the edit, free on this computer: "list" shows them; "new" makes a copy of --from (the current version if left out) to try something, named --name, and switches to it; "switch" works on --id from now on; "rename" names --id (the current version if left out) --name. Every other command works on the current version. Switching never loses anything: each version keeps its own changes.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct VersionCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "list" (the default), "new", "switch" or "rename".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub action: Option<VersionAction>,
    /// For new and rename: the version's name.
    #[arg(long)]
    #[serde(default)]
    pub name: Option<String>,
    /// For new: the version to copy (its id, e.g. main or alt1).
    #[arg(long)]
    #[serde(default)]
    pub from: Option<String>,
    /// For switch and rename: the version's id.
    #[arg(long)]
    #[serde(default)]
    pub id: Option<String>,
}

impl Command for VersionCmd {
    const NAME: &'static str = "version";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let mut p = Project::open(&self.project)?;
        if self.action.is_some_and(|a| a != VersionAction::List) {
            crate::agents::check_active(&p, &ctx.author)?;
        }
        let name = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let mut created = None;
        match self.action.unwrap_or(VersionAction::List) {
            VersionAction::List => {}
            VersionAction::New => {
                let from = self
                    .from
                    .clone()
                    .unwrap_or_else(|| p.current_version().to_string());
                let count = p.versions()?.len();
                let name = name
                    .map(String::from)
                    .unwrap_or_else(|| format!("Version {}", count + 1));
                created = Some(p.fork(&ctx.author, &name, &from)?);
            }
            VersionAction::Switch => {
                let id = self
                    .id
                    .as_deref()
                    .map(str::trim)
                    .ok_or_else(|| invalid("give --id, e.g. main or alt1"))?;
                if id == p.current_version() {
                    return Err(conflict(format!("{id} is already the current version")));
                }
                p.switch_version(id)?;
            }
            VersionAction::Rename => {
                let id = self
                    .id
                    .as_deref()
                    .map(|i| i.trim().to_string())
                    .unwrap_or_else(|| p.current_version().to_string());
                let name = name.ok_or_else(|| invalid("give --name"))?;
                p.rename_version(&ctx.author, &id, name)?;
            }
        }
        let p = Project::open(&self.project)?;
        let mut out = json!({ "versions": p.versions()?, "current": p.current_version() });
        if let Some(id) = created {
            out["created"] = json!(id);
        }
        Ok(out)
    }
}

/// Cloud storage and sync (Creator and up): one project on several computers. With no option, where it stands, without going online: `result`: {shared (whether it's format 4), computer (this computer's tag), format_version, sync: null or {key, last (when it last synced), waiting (history lines not sent yet), holds: [{version, user: {name}, until}] (who else is editing which version, as of the last sync: changing those is refused with `locked`)}}. With --on (a person only; an agent gets `conflict`), the project moves to format 4 for good: new proposal, version and media ids carry this computer's tag ("p12-k3f9qz", "alt3-k3f9qz", "m5-k3f9qz") so ids made on two computers never collide, and an engine older than format 4 can't open it; nothing is sent until --now. --on --dry-run (anyone) changes nothing and says what would upload, against the account's storage: `result`: {dry_run: true, would_upload: {files, bytes} (footage the account doesn't store yet), storage: {used, quota} (bytes)}. With --open <key> (a name from the app's list of synced projects), puts that project onto this computer in the folder given (new or empty) and syncs it. With --now, sends this computer's changes and takes the others' (needs the app's DenkoCut sign-in, or DENKOCUT_CLOUD_URL and DENKOCUT_CLOUD_TOKEN): the project file (without paths), the history, transcripts, measured pauses and notes; when nothing changed anywhere it's one quick check. Agent chats stay on each computer. Footage moves with --footage (give both to do both): it uploads this computer's footage the cloud doesn't have and downloads what's missing from the folder, carrying on where an interrupted run stopped, beside --now rather than in its way; one --footage runs at a time per project. Changes to a version another computer changed first, or is editing, move into a new version ("Main, your changes") and that version becomes the current one if it was: nothing is merged by guesswork, nothing is lost. `result.synced`: {sent, received (history lines), moved: [{from, to}], new_media (files that came from another computer), files_sent, files_received, holds, footage_pending (footage files --footage would move), footage_sent, footage_received (names), footage_waiting (each with why it can't move yet)}. --remove (a person only; --dry-run first says what would go) takes the project out of the cloud for every computer: its history, project file, transcripts, notes and the footage no other project uses; each computer keeps its own copy, and the others' next sync says so. `result`: {removed: {key, footage_files}}, or with --dry-run {dry_run: true, would_remove: {key, footage_files}}. --hold <version> takes a version for this computer while it's edited (give it with each --now; it's renewed once less than half of its 5 minutes is left, and lapses without), --release <version> gives it back: `result.hold` is who holds it afterwards, someone else when they're editing it.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct SyncCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Let several computers add to this project from now on. There's no way back.
    #[arg(long)]
    #[serde(default)]
    pub on: bool,
    /// Send this computer's changes to the cloud and take the others' (the edit, transcripts and notes).
    #[arg(long)]
    #[serde(default)]
    pub now: bool,
    /// Upload this computer's footage the cloud doesn't have, and download what's missing here.
    #[arg(long)]
    #[serde(default)]
    pub footage: bool,
    /// Take a version ("main", "alt2-k3f9qz") for this computer while it's edited, or renew it.
    #[arg(long, conflicts_with = "release")]
    #[serde(default)]
    pub hold: Option<String>,
    /// Give a version back once this computer is done editing it.
    #[arg(long)]
    #[serde(default)]
    pub release: Option<String>,
    /// Put the synced project with this name (from the app's list) onto this computer, in the folder given as the project (new or empty).
    #[arg(long, conflicts_with = "on")]
    #[serde(default)]
    pub open: Option<String>,
    /// Take the project out of the cloud, for every computer (a person only). Each computer keeps its own copy.
    #[arg(long, conflicts_with_all = ["on", "now", "footage", "open", "hold", "release"])]
    #[serde(default)]
    pub remove: bool,
    /// With --remove or --on: say what would happen (what goes, or what uploads), and change nothing.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for SyncCmd {
    const NAME: &'static str = "sync";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let mut out = serde_json::Map::new();
        if self.remove {
            if ctx.author.kind != AuthorKind::Human {
                return Err(conflict(
                    "only the person can take a project out of the cloud. Ask them to do it in the app.",
                ));
            }
            return crate::sync::remove(&self.project, self.dry_run);
        }
        if let Some(key) = &self.open {
            let progress = |m: &str| ctx.say(m);
            let report = crate::sync::open(&ctx.tools, &self.project, key, &progress)?;
            out.insert("synced".into(), serde_json::to_value(report)?);
        }
        let mut p = Project::open(&self.project)?;
        if self.on && self.dry_run {
            return crate::sync::upload_preview(&p);
        }
        if self.on {
            if ctx.author.kind != AuthorKind::Human {
                return Err(conflict(
                    "only the person can turn sync on for a project. Ask them to turn it on in the app.",
                ));
            }
            p.share_across_computers()?;
            crate::sync::start(&p)?;
        }
        if self.now || self.footage {
            if !p.shared_across_computers() {
                return Err(conflict(
                    "sync isn't on for this project. Only the person can turn it on, in the app.",
                ));
            }
            let progress = |m: &str| ctx.say(m);
            let mut report = if self.now {
                crate::sync::sync_edit(&self.project, &progress)?
            } else {
                crate::sync::Report::default()
            };
            if self.footage {
                crate::sync::sync_footage(&self.project, &mut report, &progress)?;
            }
            out.insert("synced".into(), serde_json::to_value(report)?);
        }
        if let Some(version) = self.hold.as_ref().or(self.release.as_ref()) {
            let hold = crate::sync::hold(&self.project, version, self.release.is_some())?;
            out.insert("hold".into(), serde_json::to_value(hold)?);
        }
        let p = Project::open(&self.project)?;
        out.insert("shared".into(), json!(p.shared_across_computers()));
        out.insert("computer".into(), json!(crate::project::computer_tag()?));
        out.insert("format_version".into(), json!(p.file.format_version));
        out.insert("sync".into(), crate::sync::status(&p)?);
        Ok(Value::Object(out))
    }
}

/// What `moments` does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum MomentsAction {
    #[default]
    List,
    Add,
    Remove,
    Set,
    Suggest,
}

/// What a B-roll moment is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum MomentKind {
    Graphic,
    Clip,
}

impl MomentKind {
    fn name(self) -> &'static str {
        match self {
            MomentKind::Graphic => "graphic",
            MomentKind::Clip => "clip",
        }
    }
}

/// B-roll moments: stretches of the transcript marked as places for a graphic or one of your clips, with a brief of what to show. They're suggestions kept beside the transcript (not changes): placing something for one is the change. "list" (the default) shows them in the order they play, each with its time (null while its words are cut), state ("suggested", "waiting" while a proposal for it waits, "placed") and placed item. "add" needs --words; "remove" and "set" need --id; "suggest" adds one for each spoken number, percentage or sum of money that has none yet (kind graphic, brief "Stat: ..."); every other moment is yours to add.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct MomentsCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "list" (the default), "add", "remove", "set" or "suggest".
    #[arg(long, value_enum, default_value_t = MomentsAction::List)]
    #[serde(default)]
    pub action: MomentsAction,
    /// For add: the words, e.g. m1.w10..m1.w15 (one clip).
    #[arg(long)]
    #[serde(default)]
    pub words: Option<String>,
    /// For add and set: "graphic" (the default for add) or "clip".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub kind: Option<MomentKind>,
    /// For add and set: what to show, up to 500 characters.
    #[arg(long)]
    #[serde(default)]
    pub brief: Option<String>,
    /// For remove and set: the moment's id, e.g. mo3.
    #[arg(long)]
    #[serde(default)]
    pub id: Option<String>,
}

impl Command for MomentsCmd {
    const NAME: &'static str = "moments";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let id = || {
            self.id
                .clone()
                .ok_or_else(|| invalid("give --id, the moment's id (e.g. mo3)"))
        };
        let kind = self.kind.map(MomentKind::name);
        let mut added: Option<Vec<String>> = None;
        match self.action {
            MomentsAction::List => {}
            MomentsAction::Add => {
                let words = self
                    .words
                    .as_deref()
                    .ok_or_else(|| invalid("add needs --words, e.g. m1.w10..m1.w15"))?;
                let brief = self.brief.as_deref().unwrap_or("");
                let new = crate::moments::add(&p, words, kind.unwrap_or("graphic"), brief)?;
                added = Some(vec![new]);
            }
            MomentsAction::Remove => crate::moments::remove(&p, &id()?)?,
            MomentsAction::Set => crate::moments::set(&p, &id()?, kind, self.brief.as_deref())?,
            MomentsAction::Suggest => added = Some(crate::moments::suggest(&p)?),
        }
        let mut out = crate::moments::list_json(&p)?;
        if let Some(ids) = added {
            out["added"] = json!(ids);
        }
        Ok(out)
    }
}

/// A graphics style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum GraphicsStyleChoice {
    Editorial,
    Punchy,
    Clean,
    Brand,
    Video,
}

impl GraphicsStyleChoice {
    fn name(self) -> &'static str {
        match self {
            GraphicsStyleChoice::Editorial => "editorial",
            GraphicsStyleChoice::Punchy => "punchy",
            GraphicsStyleChoice::Clean => "clean",
            GraphicsStyleChoice::Brand => "brand",
            GraphicsStyleChoice::Video => "video",
        }
    }
}

/// The type of a look made for the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum LookType {
    Serif,
    Bold,
    Sans,
    Mono,
}

impl LookType {
    fn name(self) -> &'static str {
        match self {
            LookType::Serif => "serif",
            LookType::Bold => "bold",
            LookType::Sans => "sans",
            LookType::Mono => "mono",
        }
    }
}

/// How a look made for the video moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum LookMotion {
    Calm,
    Snappy,
    Smooth,
}

impl LookMotion {
    fn name(self) -> &'static str {
        match self {
            LookMotion::Calm => "calm",
            LookMotion::Snappy => "snappy",
            LookMotion::Smooth => "smooth",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum LookGround {
    Flat,
    Gradient,
    Paper,
    Contour,
    Rays,
}

impl LookGround {
    fn ground(self) -> denkocut_motion::Ground {
        use denkocut_motion::Ground;
        match self {
            LookGround::Flat => Ground::Flat,
            LookGround::Gradient => Ground::Gradient,
            LookGround::Paper => Ground::Paper,
            LookGround::Contour => Ground::Contour,
            LookGround::Rays => Ground::Rays,
        }
    }
}

/// The project's graphics style: the look every graphic is drawn in (type, colours, corners, how things move and the ground behind full-frame graphics). "video" (Made for this video) is a look made for this video from parts: a type (--type), a motion (--motion) and three colours, which start as the video's own, worked out from its graded frames (a dark surface tinted like its shadows, a near-white ink, and an accent opposite its colour cast, amber when it has none). Each part left out keeps the current look's, so you can change one at a time; giving any part without --style chooses "video". The built-in looks are "editorial" (Quiet editorial: serif, calm, gold, on paper), "punchy" (Bold and fast, on a gradient), "clean" (Clean and clear, on white with contour lines) and "brand" (Your brand: Clean and clear in the brand kit's font and colours; `conflict` when there's no kit on this computer). Before a video's first graphic, when no look was ever chosen, `graphic` proposes one itself: the brand's when there's a kit, else one made for the video, sans and smooth, for you to fit to the video. Choosing proposes the change, which restyles graphics already placed (they're drawn again when next needed); Undo brings the old style back. --ground changes the ground of any style, and alone keeps the current style. Without --style, a part or --ground it shows the current style. `result.graphics_style`: {id, name, parts? (for "video": {type, motion, ink, accent, surface}), look: {display, text (each {family, file?, weight, tracking}), italic_quotes, ink, accent, surface (colours as #rrggbb or #rrggbbaa), radius, ease ([x1, y1, x2, y2], a CSS cubic-bezier), speed, ground? (left out when flat)}, warning? (when it can't be drawn as chosen)}; `result.warnings` when the video's colours couldn't be read.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct GraphicsStyleCmd {
    /// Project folder.
    pub project: PathBuf,
    /// "editorial", "punchy", "clean", "brand" or "video". Left out: show the current style, or with a part below, "video".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub style: Option<GraphicsStyleChoice>,
    /// The type of a look made for this video: "serif" (a serif for titles, numbers, names and quotes, over a sans for small text), "bold" (a heavy sans), "sans" (a crisp sans) or "mono" (a monospace for titles, numbers and names, over a sans). Starts as sans.
    #[arg(long = "type", value_enum)]
    #[serde(default, rename = "type")]
    pub kind: Option<LookType>,
    /// How a look made for this video moves: "calm" (slow, settling softly), "snappy" (fast, with a little overshoot) or "smooth" (even and quick). Starts as smooth.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub motion: Option<LookMotion>,
    /// The accent of a look made for this video (numbers, rules, bars and highlighted words): #rrggbb, or "video" for the one worked out from the video.
    #[arg(long)]
    #[serde(default)]
    pub accent: Option<String>,
    /// The text colour of a look made for this video: #rrggbb, or "video".
    #[arg(long)]
    #[serde(default)]
    pub ink: Option<String>,
    /// The plate behind the text of a look made for this video: #rrggbb, #rrggbbaa (the last two digits let the picture show through), or "video".
    #[arg(long)]
    #[serde(default)]
    pub surface: Option<String>,
    /// What fills the frame behind a graphic that covers it (a full-frame title, or a drawing with a backdrop, full-frame or beside the speaker), drawn from the look's surface, accent and ink: "flat" (the surface alone), "gradient" (soft fields of the accent drifting slowly, with film grain), "paper" (a still mottle with grain), "contour" (thin lines as on a map, slowly shifting) or "rays" (light from above the frame, slow rays turning through it). Left out: the style's own (editorial paper, punchy gradient, clean and brand contour, a look made for the video gradient), or the one given before for the same style. A drawing's own `ground` overrides it.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub ground: Option<LookGround>,
    /// Why this style suits the video.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
}

impl Command for GraphicsStyleCmd {
    const NAME: &'static str = "graphics-style";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let parts = crate::graphics::LookArgs {
            kind: self.kind.map(|k| k.name().to_string()),
            motion: self.motion.map(|m| m.name().to_string()),
            accent: self.accent.clone(),
            ink: self.ink.clone(),
            surface: self.surface.clone(),
        };
        let current = crate::graphics::style_id(&edit).to_string();
        let choice = match self.style {
            None if !parts.given() && self.ground.is_none() => {
                let style = crate::graphics::current_style(&edit);
                return Ok(json!({ "graphics_style": style }));
            }
            None if !parts.given() => {
                <GraphicsStyleChoice as clap::ValueEnum>::from_str(&current, true)
                    .unwrap_or(GraphicsStyleChoice::Editorial)
            }
            None => GraphicsStyleChoice::Video,
            Some(c) if c != GraphicsStyleChoice::Video && parts.given() => {
                return Err(invalid(
                    "--type, --motion, --accent, --ink and --surface make a look for this video: give them with --style video, or without --style",
                ));
            }
            Some(c) => c,
        };
        let id = choice.name();
        let ground = match self.ground {
            Some(g) => Some(g.ground()),
            None if id == current => edit.graphics_ground,
            None => None,
        };
        let (op, mut style, warning) = if choice == GraphicsStyleChoice::Video {
            let (look, warning) = crate::graphics::video_parts(&ctx.tools, &p, &edit, &parts)?;
            let style = crate::graphics::video_style(&look);
            let op = Operation::SetGraphicsStyle {
                style: id.into(),
                look: Some(look),
                ground,
            };
            (op, style, warning)
        } else {
            let kit = if id == "brand" {
                crate::brand::load()?
            } else {
                None
            };
            let style = crate::graphics::style(id, kit.as_ref())?;
            let op = Operation::SetGraphicsStyle {
                style: id.into(),
                look: None,
                ground,
            };
            (op, style, None)
        };
        if let Some(g) = ground {
            style.look.ground = g;
        }
        let reason = self
            .reason
            .unwrap_or_else(|| format!("Graphics in the {} style", style.name));
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        out["graphics_style"] = json!(style);
        if let Some(w) = warning {
            out["warnings"] = json!([w]);
        }
        Ok(out)
    }
}

/// Your brand kit, kept on this computer for every project (never in a project) and free: a logo, a font, colours and a caption style, used by the "brand" graphics style. Files are used where they are, never copied. With no options it shows the kit. Values left out keep theirs; an empty value (or "none") takes one away; --clear removes the whole kit first. `result`: {logo, font, font_file (whether font is a file), colors, caption_style, set_up, path (the kit's file)}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct BrandKitCmd {
    /// A .png or .svg logo file.
    #[arg(long)]
    #[serde(default)]
    pub logo: Option<String>,
    /// A .ttf, .otf, .woff or .woff2 file, or the name of a font installed on this computer.
    #[arg(long)]
    #[serde(default)]
    pub font: Option<String>,
    /// Up to five colours, #rrggbb or #rgb, separated by commas: the accent, then the text, then the background.
    #[arg(long)]
    #[serde(default)]
    pub colors: Option<String>,
    /// The kit's caption style: "outline", "shadow", "boxed", "highlight" or "keywords".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub caption_style: Option<CaptionStyle>,
    /// Remove the whole kit (before any other values given).
    #[arg(long)]
    #[serde(default)]
    pub clear: bool,
}

impl Command for BrandKitCmd {
    const NAME: &'static str = "brand-kit";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let change = crate::brand::Change {
            logo: self.logo,
            font: self.font,
            colors: self.colors,
            caption_style: self.caption_style.map(|c| c.name().to_string()),
            clear: self.clear,
        };
        crate::brand::update_in(&crate::brand::config_dir()?, &change)
    }
}

/// The person's editing preferences: how they like their videos edited, as plain Markdown, kept on this computer for every project (no project argument) and free. Follow them before DenkoCut's general editing guidance (its skills, playbooks and this guide's defaults); what the person asks for on a video wins over them. Over MCP and in the desktop app they're already in your instructions. With no options it shows them. --body or --file saves new ones (write them from the person's own videos with `reference`, or when they tell you how they like things done, keeping what they wrote unless they say otherwise); the version before is kept beside them as editing-preferences.previous.md. --clear removes them. `result`: {set_up, path (the file), body}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct EditingPreferencesCmd {
    /// Save these preferences (Markdown), replacing the ones there. May start with "-" (a list).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub body: Option<String>,
    /// Save the preferences in this file instead.
    #[arg(long)]
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// Remove them.
    #[arg(long)]
    #[serde(default)]
    pub clear: bool,
}

impl Command for EditingPreferencesCmd {
    const NAME: &'static str = "editing-preferences";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        use crate::preferences;
        let dir = crate::brand::config_dir()?;
        let prefs = match (self.body, self.file, self.clear) {
            (None, None, false) => preferences::load_from(&dir)?,
            (Some(body), None, false) => preferences::save_in(&dir, &body)?,
            (None, Some(file), false) => {
                preferences::save_in(&dir, &std::fs::read_to_string(file)?)?
            }
            (None, None, true) => preferences::clear_in(&dir)?,
            _ => return Err(invalid("give one of --body, --file or --clear")),
        };
        Ok(json!(prefs))
    }
}

/// The video's notes: its brief and the person's standing instructions for this video (the audience, a target length, "keep B-roll minimal"), one short Markdown file every agent on the video reads, so what the person tells one agent reaches the others. With no options it shows them. When the person gives the brief or an instruction meant for the whole video, --add it as one short line in their words; --body rewrites them all (to drop what no longer holds, or when they're near the limit); --clear removes them. They hold at most 4000 characters; the version before a change is kept beside them as notes.previous.md. Not for one-off requests, what you changed (that's in the history), or how the person edits every video (`editing-preferences`). `result`: {path (the file), body (empty when there are none)}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct NotesCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Add this line at the end. May start with "-" (a list item).
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub add: Option<String>,
    /// Replace the notes with this text (Markdown). May start with "-".
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub body: Option<String>,
    /// Remove them.
    #[arg(long)]
    #[serde(default)]
    pub clear: bool,
}

impl Command for NotesCmd {
    const NAME: &'static str = "notes";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        use crate::notes;
        let p = Project::open(&self.project)?;
        let notes = match (self.add, self.body, self.clear) {
            (None, None, false) => notes::load(&p.dir)?,
            (add, body, clear) => {
                let _lock = p.write_lock()?;
                crate::agents::check_active(&p, &ctx.author)?;
                match (add, body, clear) {
                    (Some(line), None, false) => notes::add(&p.dir, &line)?,
                    (None, Some(body), false) => notes::save(&p.dir, &body)?,
                    (None, None, true) => notes::clear(&p.dir)?,
                    _ => return Err(invalid("give one of --add, --body or --clear")),
                }
            }
        };
        Ok(json!(notes))
    }
}

/// Reference videos: the person's own videos (or ones they want theirs edited like), studied so you can write their editing preferences. They're kept in one DenkoCut project on this computer, outside any video's project (no project argument; `result.project` is its folder, for `shots`, `transcript`, `faces` and `music`): each video is a clip of its main video, in the order added, and `in_main_video` says where. --action add takes --url YouTube links (only YouTube for now; downloaded as a 720p copy with yt-dlp; one video each, no playlists or live streams; a video from anywhere else is added as a file) and --file videos on this computer (used where they are, never copied); a source added before isn't added again. --dry-run says what would be added and changes nothing. list (the default) gives `videos[]` of {media, title, source, duration, transcribed}. study measures how each one (or --media) is edited, transcribing it first with the person's speech engine: `videos[]` of {media, title, source, duration, width, height, fps, in_main_video {from, to}, picture {shots, cuts_per_minute, shot_seconds {median, p10, p90}, opening_cuts_per_minute (first 30 s), pace (cuts a minute in each 30 s)}, speech {words, words_per_minute, pauses_per_minute and pause_seconds (gaps of 0.3 to 3 s), stretches_without_speech (over 3 s), filler_words_per_minute, cuts_between_words (share of cuts during speech that fall between words: low when the picture cuts while the voice carries on, as over B-roll or a screen recording)} or null, framing {face_on_screen (share), face_height, punch_ins_per_minute, pull_outs_per_minute, framing_changes_at_cuts (share)} or null, sound {loudness_lufs, speech_lufs, pauses_lufs, sound_under_pauses} or null, missing (what couldn't be measured, and why)}. Then look at the picture with `shots <project> --from --to --sheet` (the opening, a stretch in the middle and the end of each) and save the preferences with `editing-preferences`. clear deletes the references project and its downloaded copies (files from elsewhere stay). setup downloads the programs YouTube links need, when `add` fails with `tool_missing` or a YouTube download stops working: yt-dlp, and Deno, which runs YouTube's player script for it with no file or network access. It fetches the latest release of each from GitHub (yt-dlp about 24 MB, Deno about 43 MB), checks it against the checksum GitHub gives, and keeps a copy that's already the latest: {tools: [{tool, version, path, kept (already the latest)}], folder}. With --dry-run: {dry_run, would_download: [{tool, version, bytes}] (the latest releases not here yet), folder}, and nothing is downloaded.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ReferenceCmd {
    /// list (the default), add, study, clear or setup.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub action: Option<ReferenceAction>,
    /// add: a YouTube link to a video (repeat for more). A video from anywhere else goes in with --file.
    #[arg(long)]
    #[serde(default)]
    pub url: Vec<String>,
    /// add: a video file on this computer (repeat for more).
    #[arg(long)]
    #[serde(default)]
    pub file: Vec<PathBuf>,
    /// study: only this video (its id, e.g. m2).
    #[arg(long)]
    #[serde(default)]
    pub media: Option<String>,
    /// add and setup: say what would be added or downloaded, and download or change nothing.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum ReferenceAction {
    List,
    Add,
    Study,
    Clear,
    Setup,
}

impl Command for ReferenceCmd {
    const NAME: &'static str = "reference";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        use crate::references;
        let root = references::folder()?;
        let say = |m: &str| ctx.say(m);
        match self.action.unwrap_or(ReferenceAction::List) {
            ReferenceAction::List => {
                if !Project::exists(&root) {
                    return Ok(json!({ "project": root.display().to_string(), "videos": [] }));
                }
                references::list(&Project::open(&root)?)
            }
            ReferenceAction::Add => {
                if self.url.is_empty() && self.file.is_empty() {
                    return Err(invalid("give a video to add with --url or --file"));
                }
                let links = self
                    .url
                    .iter()
                    .map(|u| references::check_link(u))
                    .collect::<Result<Vec<_>>>()?;
                if self.dry_run {
                    if !links.is_empty() {
                        ctx.tools.ytdlp()?;
                    }
                    return Ok(json!({
                        "dry_run": true,
                        "project": root.display().to_string(),
                        "would_download": links,
                        "would_add": self.file,
                        "runs": "on this computer: links are downloaded as a 720p copy into the references folder; files are used where they are",
                    }));
                }
                let mut added = Vec::new();
                for link in &links {
                    added.push(references::add_link(&ctx.tools, &root, link, &say)?);
                }
                for file in &self.file {
                    added.push(references::add_path(&ctx.tools, &root, file, &say)?);
                }
                Ok(json!({ "project": root.display().to_string(), "added": added }))
            }
            ReferenceAction::Study => {
                if !Project::exists(&root) {
                    return Err(conflict(
                        "there are no reference videos yet: add some with --action add",
                    ));
                }
                let project = Project::open(&root)?;
                let ids: Vec<String> = match &self.media {
                    Some(m) => vec![project.media(m)?.id.clone()],
                    None => project.file.media.iter().map(|m| m.id.clone()).collect(),
                };
                let mut videos = Vec::new();
                for id in ids {
                    videos.push(references::study(&ctx.tools, &project, &id, &say)?);
                }
                Ok(json!({ "project": root.display().to_string(), "videos": videos }))
            }
            ReferenceAction::Clear => Ok(json!({ "cleared": references::clear(&root)? })),
            ReferenceAction::Setup => {
                use crate::link_tools::{self, DENO, YT_DLP};
                let folder = link_tools::tools_dir()?;
                let tools = [&YT_DLP, &DENO];
                let releases = tools
                    .iter()
                    .map(|t| link_tools::latest(t))
                    .collect::<Result<Vec<_>>>()?;
                let current = |t: &link_tools::LinkTool, r: &link_tools::Release| {
                    link_tools::is_current(t, r, &folder)
                };
                if self.dry_run {
                    let would: Vec<_> = tools
                        .iter()
                        .zip(&releases)
                        .filter(|(t, r)| !current(t, r))
                        .map(|(_, r)| r.clone())
                        .collect();
                    return Ok(json!({
                        "dry_run": true,
                        "would_download": would,
                        "folder": folder.display().to_string(),
                    }));
                }
                crate::speech_models::start();
                let total: u64 = tools
                    .iter()
                    .zip(&releases)
                    .filter(|(t, r)| !current(t, r))
                    .map(|(_, r)| r.bytes)
                    .sum();
                let mut before = 0;
                let mut set_up = Vec::new();
                for (tool, release) in tools.iter().zip(&releases) {
                    let done = link_tools::set_up(tool, release, &folder, before, total, &say)?;
                    if !done.kept {
                        before += release.bytes;
                    }
                    set_up.push(done);
                }
                Ok(json!({ "tools": set_up, "folder": folder.display().to_string() }))
            }
        }
    }
}

/// Shows or changes how clips are transcribed, kept on this computer for every project (no project argument): the speech engine, names and words to spell right, and the engines' models. Whisper (large-v3 turbo) is used unless another is chosen. An engine on this computer needs its model: --download fetches it from its publisher on Hugging Face (Whisper 574 MB, Parakeet v2 661 MB, Parakeet v3 671 MB), with the speech check that `transcribe --speech-only` uses (Silero VAD, 0.9 MB), checks them and puts them with DenkoCut's models; a stopped download carries on from where it was. --remove deletes one DenkoCut downloaded. Only a person can choose a cloud service (it sends the clips' sound there, billed to their own account). `result`: {engine (the one `transcribe` uses), chosen (whether the person chose it), terms, engines[] ({id, name, cloud, ready, why: what's missing when not ready, model: null for a service, else {bytes: its download's size with the speech check, found: whether a model for it is on this computer, removable: whether --remove can delete it}}), models (the folder downloads go to), path}. With --dry-run: {dry_run, would_download: {engine, bytes, to} or null, would_remove: {engine, path} or null}, and nothing is downloaded, deleted or saved.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct TranscriptionCmd {
    /// The engine `transcribe` uses: "whisper", "parakeet-v2" (English) or "parakeet-v3" (25 European languages) on this computer, or "deepgram", "assemblyai", "elevenlabs" or "denkocut" (in the cloud: only the person can choose one; an agent gets `conflict`).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub engine: Option<transcribe::SpeechEngine>,
    /// Names and words to spell right, separated by commas. An empty value clears them.
    #[arg(long)]
    #[serde(default)]
    pub terms: Option<String>,
    /// Download an engine's model: "whisper", "parakeet-v2" or "parakeet-v3".
    #[arg(long, value_enum)]
    #[serde(default)]
    pub download: Option<transcribe::SpeechEngine>,
    /// Delete an engine's model that DenkoCut downloaded: "whisper", "parakeet-v2" or "parakeet-v3" (`not_found` for one it didn't).
    #[arg(long, value_enum)]
    #[serde(default)]
    pub remove: Option<transcribe::SpeechEngine>,
    /// Show what --download or --remove would do, and do nothing.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for TranscriptionCmd {
    const NAME: &'static str = "transcription";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        use crate::speech_models::{self, SpeechModel};
        use transcribe::SpeechEngine as E;
        let dir = crate::brand::config_dir()?;
        let models = speech_models::downloads_dir()?;
        let model_of = |engine: E| {
            SpeechModel::for_engine(engine).ok_or_else(|| {
                invalid(format!(
                    "{} runs in the cloud: it has no model to download or remove.",
                    engine.label()
                ))
            })
        };
        let found = |tools: &Tools, engine: E| match engine {
            E::Whisper => tools.whisper_model.clone(),
            E::ParakeetV2 => tools.parakeet_v2.clone(),
            E::ParakeetV3 => tools.parakeet_v3.clone(),
            _ => None,
        };
        let downloaded = |tools: &Tools, engine: E| -> Option<PathBuf> {
            let at = found(tools, engine)?;
            (at == SpeechModel::for_engine(engine)?.path_in(&models)).then_some(at)
        };
        let not_downloaded = |engine: E| {
            not_found(format!(
                "{} has no model DenkoCut downloaded.",
                engine.label()
            ))
        };
        if self.dry_run {
            let would_download = match self.download {
                Some(e) => Some(json!({
                    "engine": e.name(),
                    "bytes": model_of(e)?.bytes() + speech_models::SPEECH_CHECK.bytes(),
                    "to": models.display().to_string(),
                })),
                None => None,
            };
            let would_remove = match self.remove {
                Some(e) => {
                    model_of(e)?;
                    let path = downloaded(&ctx.tools, e).ok_or_else(|| not_downloaded(e))?;
                    Some(json!({ "engine": e.name(), "path": path.display().to_string() }))
                }
                None => None,
            };
            return Ok(json!({
                "dry_run": true,
                "would_download": would_download,
                "would_remove": would_remove,
            }));
        }
        if let Some(engine) = self.download {
            let progress = |m: &str| ctx.say(m);
            speech_models::download(model_of(engine)?, engine.label(), &models, &progress)?;
            if ctx.tools.vad_model.is_none() {
                let check = &speech_models::SPEECH_CHECK;
                speech_models::download(check, "the speech check", &models, &progress)?;
            }
        }
        if let Some(engine) = self.remove {
            let model = model_of(engine)?;
            downloaded(&ctx.tools, engine).ok_or_else(|| not_downloaded(engine))?;
            speech_models::remove(model, &models)?;
        }
        let mut settings = speech_settings::load_from(&dir)?;
        if let Some(engine) = self.engine {
            if engine.is_cloud() && ctx.author.kind != AuthorKind::Human {
                return Err(conflict(format!(
                    "only the person can choose to send their clips' sound to {}.",
                    engine.label()
                )));
            }
            settings.engine = Some(engine);
        }
        if let Some(terms) = &self.terms {
            settings.terms = speech_settings::parse_terms(terms);
        }
        if self.engine.is_some() || self.terms.is_some() {
            speech_settings::save_to(&dir, &settings)?;
        }
        // Look again: a model may have come or gone.
        let tools = Tools::locate();
        let engines: Vec<Value> = E::ALL
            .iter()
            .map(|&e| {
                let ready = e.ready(&tools);
                let model = SpeechModel::for_engine(e).map(|m| {
                    json!({
                        "bytes": m.bytes() + speech_models::SPEECH_CHECK.bytes(),
                        "found": found(&tools, e).is_some(),
                        "removable": downloaded(&tools, e).is_some(),
                    })
                });
                json!({
                    "id": e.name(),
                    "name": e.label(),
                    "cloud": e.is_cloud(),
                    "ready": ready.is_ok(),
                    "why": ready.err(),
                    "model": model,
                })
            })
            .collect();
        Ok(json!({
            "engine": settings.engine(&tools).name(),
            "chosen": settings.engine.is_some(),
            "terms": settings.terms,
            "engines": engines,
            "models": models.display().to_string(),
            "path": dir.join(speech_settings::FILE).display().to_string(),
        }))
    }
}

/// A graphic's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(inline)]
pub enum GraphicLayout {
    Stat,
    Title,
    Lower,
    Quote,
    Phrase,
    List,
    Mark,
    Flow,
    Compare,
    Chart,
    Stage,
    Drawing,
}

impl GraphicLayout {
    fn name(self) -> &'static str {
        match self {
            GraphicLayout::Stat => "stat",
            GraphicLayout::Title => "title",
            GraphicLayout::Lower => "lower",
            GraphicLayout::Quote => "quote",
            GraphicLayout::Phrase => "phrase",
            GraphicLayout::List => "list",
            GraphicLayout::Mark => "mark",
            GraphicLayout::Flow => "flow",
            GraphicLayout::Compare => "compare",
            GraphicLayout::Chart => "chart",
            GraphicLayout::Stage => "stage",
            GraphicLayout::Drawing => "drawing",
        }
    }
}

/// Put a graphic on a video track over the main video (V2 by default), or change one (--item): a stat, title, lower third, quote, key phrase or list (--layout) with its main and small text; an illustration: a flow (steps joined by arrows), a before and after (compare) or a bar chart, with icons (--icon) on titles, lists, flows and before and afters; or a mark: the highlighter over a box of a picture the person placed (--on, --box); or a drawing (--layout drawing, --drawing): a picture you draw part by part, for what no layout shows, such as a diagram. A key phrase's words, a list's points, a flow's steps, the after of a before and after and a chart's bars come up as the voice says them while it's on screen (matched to the transcript, so they follow cuts): start it just before the first is said. It starts on a B-roll moment's first kept word (--moment) or at an output time (--at) and stays with that moment when the edit changes. The engine draws it in the project's graphics style: export draws every graphic it needs, and `graphic-render` draws one now to check it; `timeline` shows each graphic's render as "ready" or "missing". Blend with the shot: grade (the shot's colour grade), drift (a slow, slight move, like a handheld camera), grain (the shot's grain, or a light one). It keeps off the speaker's face in each format (from `faces`): a stat or lower third sits on the left, or the right when the face is on the left; a list or chart sits on the left too, or the right; a title, quote, flow or before and after sits on a centred card; a key phrase sits across the lower middle, above the captions; a stage fills the frame with its headline and illustration on the side away from the speaker, who is always cut out to stand in front of it (needs the person cut-out model; move their piece to the other side with `transform --key` first when they're centred); a mark stays on its picture; one that would still cover the face fills the frame instead (`timeline`'s `render.place`: usual, right or full). --over-face true lets it sit over the face, only when the person asks. Placing it yourself in the app applies at once ("Placed by you"); an agent's graphic waits for review.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct GraphicCmd {
    /// Project folder.
    pub project: PathBuf,
    /// Start on this B-roll moment's first kept word, e.g. mo3 (records the moment too).
    #[arg(long)]
    #[serde(default)]
    pub moment: Option<String>,
    /// Or start at this time of the finished video, in seconds.
    #[arg(long, allow_hyphen_values = true)]
    #[serde(default)]
    pub at: Option<f64>,
    /// "stat", "title", "lower" (a lower third), "quote", "phrase" (a key phrase of a few words, on the picture with no card), "list" (2 to 6 points, numbered or with icons), "flow" (how something works: 2 to 4 steps joined by arrows), "compare" (a before and an after, an arrow between), "chart" (2 to 6 bars on one scale from zero; the last is the answer, in the accent), "stage" (a designed set that fills the frame for the speaker to stand in front of: a headline of a few words, with --small's words marked, and an illustration named in --icon) "mark" (the highlighter over a box of one of the person's own pictures: --on and --box, no text) or "drawing" (the parts in --drawing, no --main or --small). Defaults to title; --item keeps its own.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub layout: Option<GraphicLayout>,
    /// The main text (up to 200 characters, needed): a stat's number, written as it should end (it counts up to it: 40%, $1.2M, 10,000 users), a title, a lower third's name, a quote's words, a key phrase's or a stage's headline, a list's points or a flow's steps (separated by semicolons: "Write the brief; Review once; Approve"), a before and after's two sides ("3 days in the editor; 10 minutes") or a chart's bars, each "label: value" with the value a number as it should show ("2024: 31k; 2025: 85k").
    #[arg(long)]
    #[serde(default)]
    pub main: Option<String>,
    /// The small text (up to 300 characters): a stat's label, a title's kicker (above it), a lower third's role, who said a quote, the words of a key phrase or a stage's headline to mark with the highlighter (comma-separated runs of its words: "guessing, what works"), a list's, flow's or chart's title, or a before and after's two labels ("Then; Now"; left out: Before and After).
    #[arg(long)]
    #[serde(default)]
    pub small: Option<String>,
    /// Icons by name: a title's one, or one for each of a list's points, a flow's steps or a before and after's two sides, separated by semicolons (or one for all), e.g. "folder; text; film"; "none" clears them. Objects and symbols, never people: laptop, desktop, phone, server, database, cloud, code, terminal, document, folder, video, microphone, mail, chat, clock, money, growth, check, cross, lock, idea, rocket and more (an unknown name's error lists them all). A stage's one illustration: video (a player with stars and reactions), reviews (cards of five-star reviews), growth (a dashboard whose bars climb), chat (a conversation with a reaction) or browser (a web page with a button pressed).
    #[arg(long)]
    #[serde(default)]
    pub icon: Option<String>,
    /// A drawing's parts, with --layout drawing: boxes, ellipses, lines and arrows that draw on, outlines and words, each placed on a 1920 by 1080 canvas, coming in at its time (`at`) or as words of the voice are said (`on`), and changing in steps (`then`). On the command line, its JSON ({"parts": [...]}) or the path of a file that holds it. It stays where you draw it, face or not: look at it over the video (`graphic-preview --item <id> --still`). A part that can't be drawn is refused by its number (`invalid_input`).
    #[arg(long, value_parser = crate::graphics::read_drawing)]
    #[serde(default)]
    pub drawing: Option<denkocut_motion::Drawing>,
    /// How long it plays, 1 to 20 seconds (default 4).
    #[arg(long)]
    #[serde(default)]
    pub seconds: Option<f64>,
    /// How it blends with the shot, comma-separated: grade, drift, grain, behind, beside (or none). behind: the speaker stands in front of it, cut out of the picture on this computer (needs the person cut-out model; not with drift); a key phrase behind them is set large across the room, which dims, its marked words kept clear of them. beside (a drawing only; not with drift or behind): it takes the part of the frame away from the speaker while the shot moves aside to keep them in the rest.
    #[arg(long)]
    #[serde(default)]
    pub blend: Option<String>,
    /// v2 (the default), another video track, or "new".
    #[arg(long)]
    #[serde(default)]
    pub track: Option<String>,
    /// true lets it sit over the speaker's face, only when the person asks for that. By default (false) it keeps off the face and the captions: a stat or a lower third moves to the other side, and anything still in the way moves above or below the face, never hiding the speaker.
    #[arg(long)]
    #[serde(default)]
    pub over_face: Option<bool>,
    /// A mark's picture: the id of one of the person's clips or stills placed on a video track (e.g. p7). The mark starts with it, lasts as long and goes on the track above it, unless --at, --seconds or --track say otherwise.
    #[arg(long)]
    #[serde(default)]
    pub on: Option<String>,
    /// A mark's box on its picture: x,y,w,h as fractions of the picture (0,0 is its top left), e.g. 0.1,0.42,0.5,0.08 for a line of a screenshot. It follows the picture's framing, size and place in each format (not a turn or keyframed moves).
    #[arg(long = "box")]
    #[serde(default, rename = "box")]
    pub area: Option<String>,
    /// Change this graphic (its id, e.g. p12) instead of placing a new one. Values left out keep theirs.
    #[arg(long)]
    #[serde(default)]
    pub item: Option<String>,
    /// Why this graphic helps.
    #[arg(long)]
    #[serde(default)]
    pub reason: Option<String>,
    /// Apply straight away instead of only proposing.
    #[arg(long)]
    #[serde(default)]
    pub apply: bool,
    /// Show what would be recorded without recording anything.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for GraphicCmd {
    const NAME: &'static str = "graphic";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let _lock = Project::edit_lock(&self.project)?;
        let mut p = Project::open(&self.project)?;
        let edit = p.edit()?;
        let segs = render::segments(&p, &edit);
        let args = crate::graphics::PlaceArgs {
            moment: self.moment.clone(),
            at: self.at,
            layout: self.layout.map(|l| l.name().to_string()),
            main: self.main.clone(),
            small: self.small.clone(),
            seconds: self.seconds,
            blend: self.blend.clone(),
            track: self.track.clone(),
            item: self.item.clone(),
            over_face: self.over_face,
            on: self.on.clone(),
            area: self.area.clone(),
            icon: self.icon.clone(),
            drawing: self.drawing.clone(),
        };
        let (op, what) = crate::graphics::place_op(&p, &edit, &segs, &args)?;
        let behind = |b: &str| b.split(',').any(|x| x.trim() == "behind");
        if self.blend.as_deref().is_some_and(behind) || self.layout == Some(GraphicLayout::Stage) {
            ctx.tools.cutout_model()?;
        }
        // A video's first graphic, with no look chosen: one is proposed first.
        let look = crate::graphics::first_look(&ctx.tools, &p, &edit)?;
        if self.dry_run {
            edit::check_unlocked(&edit, &op)?;
            let mut preview = edit.clone();
            edit::apply_operation(&mut preview, "preview", &op);
            let mut out = json!({
                "dry_run": true,
                "operation": op,
                "planned_duration": render::snapped_duration(&p, &preview),
            });
            if let Some((_, style, _)) = &look {
                out["graphics_style"] = json!(style);
            }
            return Ok(out);
        }
        let mut notes = Vec::new();
        let mut warnings = Vec::new();
        let mut chosen = None;
        // What the edit will be, to say how the video uses its graphics.
        let mut after = edit.clone();
        if let Some((look_op, style, warning)) = look {
            edit::apply_operation(&mut after, "look", &look_op);
            let reason = match &style.parts {
                Some(_) => "One look for every graphic in this video, in its own colours",
                None => {
                    "One look for every graphic in this video, in your brand's font and colours"
                }
            };
            let made = propose_maybe_apply(ctx, &mut p, reason, look_op, self.apply)?;
            let look_id = made["proposal"]["id"].as_str().unwrap_or_default();
            let text = match &style.parts {
                Some(parts) => format!(
                    "No look was chosen for this video's graphics, so {look_id} proposes one made for it: {} type, {} motion, accent {} from the video's colours. Fit it to the video before placing more: `graphics-style --type serif|bold|sans|mono --motion calm|snappy|smooth` (parts left out stay).",
                    parts.kind, parts.motion, parts.accent
                ),
                None => format!(
                    "No look was chosen for this video's graphics, so {look_id} proposes your brand's: the brand kit's font and colours."
                ),
            };
            notes.push(json!({ "kind": "look", "text": text }));
            warnings.extend(warning);
            chosen = Some(style);
        }
        let reason = self.reason.unwrap_or(what);
        let placing = op.clone();
        let mut out = propose_maybe_apply(ctx, &mut p, &reason, op, self.apply)?;
        let proposal = out["proposal"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let id = self.item.unwrap_or_else(|| proposal.clone());
        out["item"] = json!(id);
        edit::apply_operation(&mut after, &proposal, &placing);
        let segs_after = render::segments(&p, &after);
        let found = crate::graphic_notes::notes(&p, &after, &segs_after);
        notes.extend(
            crate::graphic_notes::about(found, &id)
                .iter()
                .map(|n| json!(n)),
        );
        if let Some(style) = chosen {
            out["graphics_style"] = json!(style);
        }
        let unsaid = crate::graphics::unsaid(&p, &after, &segs_after, &id);
        if !unsaid.is_empty() {
            warnings.push(format!(
                "Nobody says {} while this drawing is on screen, so what waits for it comes in at the drawing's start. Give `on` words as the transcript writes them, or use `at`.",
                unsaid
                    .iter()
                    .map(|w| format!("\"{w}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !notes.is_empty() {
            let mut all = out["notes"].as_array().cloned().unwrap_or_default();
            all.extend(notes);
            out["notes"] = json!(all);
        }
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        Ok(out)
    }
}

/// Draw a graphic's frames for a target now, as export would: a QuickTime Animation .mov with transparency in `.denkocut/graphics/renders/`, and the checks of its frames (text inside the safe area, contrast, overlaps, something always moving). Export draws every graphic it needs by itself; this checks one first. A graphic drawn before isn't drawn again. `result`: {item, target, status ("ready": drawn before, "drawn": just now, "missing": a dry run's), path, width, height, fps, frames, seconds, checks ([{name, passed, detail}], null until drawn), warnings}.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct GraphicRenderCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The graphic's id, e.g. p12 (`--id` works too).
    #[arg(long, alias = "id")]
    #[serde(alias = "id")]
    pub item: String,
    /// "16x9", "9x16", "1x1" or "4x5" (the Square and Instagram feed presets' shapes): each has its own render and its own checks, at the full size of that shape. Left out: 16x9, and on a vertical video `warnings` says to check 9x16 too, where text must be bigger and clear of the apps' buttons.
    #[arg(long)]
    #[serde(default)]
    pub target: Option<String>,
    /// Say whether it's drawn, without drawing it.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for GraphicRenderCmd {
    const NAME: &'static str = "graphic-render";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let target = self.target.clone().unwrap_or_else(d_target);
        let mut out =
            crate::graphics::render_now(&ctx.tools, &p, &self.item, &target, self.dry_run)?;
        if let (None, Some(warning), Some(warnings)) = (
            &self.target,
            crate::graphics::tall_unchecked(&p),
            out["warnings"].as_array_mut(),
        ) {
            warnings.push(warning.into());
        }
        Ok(out)
    }
}

/// Draw a graphic small, as PNG pictures, to look at it or play it: every frame, or with --still only the one where everything is on screen (the last before it leaves). A graphic on the timeline (--item, placed or waiting for review) or one not placed yet (--main, with --layout, --small and --seconds as `graphic` takes them), in the project's graphics style, exactly as export draws it but smaller. Pictures drawn before are reused, in `.denkocut/cache/graphics/`; drawing new frames clears away those of graphics that left the edit. With --item and --still it's also drawn over the main video's frame under it, where it lands in each of the project's formats, so you see it as the viewer will: look at those (`stills`) before showing the graphic to the person. `result`: {item (with --item), target, width, height, fps, seconds, still, frames (each picture's path, one per frame; with --still only that one), shown (without --still: the index of the frame where everything is on screen), stills (with --item and --still: [{target, path}], a JPEG per format; over MCP they come as images when `stills_allowed`), stills_allowed (whether the person lets pictures of this video go to an agent's AI service), strip (with --strip: {path, times (seconds into the graphic of each moment, in order), footage}), warnings}. With --sheet: {target, sheet: {path, items (the graphics' ids, in the order they're laid out, row by row), footage}, stills_allowed, warnings}. `footage` is true when a picture holds one of the project's pictures (a drawing's image); over MCP a strip or a sheet comes as an image unless it holds footage and stills aren't allowed.
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct GraphicPreviewCmd {
    /// Project folder.
    pub project: PathBuf,
    /// A graphic on the timeline, by id, e.g. p12 (`--id` works too).
    #[arg(long, alias = "id")]
    #[serde(default, alias = "id")]
    pub item: Option<String>,
    /// Or one not placed yet: "stat", "title" (the default), "lower", "quote", "phrase", "list", "flow", "compare", "chart" or "stage" (drawn without the speaker, who is cut out once it's placed; a mark is looked at with --item, on its picture), or "drawing" with --drawing.
    #[arg(long, value_enum)]
    #[serde(default)]
    pub layout: Option<GraphicLayout>,
    /// Its main text (up to 200 characters). Not with --item (`invalid_input`).
    #[arg(long)]
    #[serde(default)]
    pub main: Option<String>,
    /// Its small text (up to 300 characters).
    #[arg(long)]
    #[serde(default)]
    pub small: Option<String>,
    /// Its icons, as `graphic` takes them.
    #[arg(long)]
    #[serde(default)]
    pub icon: Option<String>,
    /// A drawing's parts, as `graphic` takes them, with --layout drawing. Words its parts wait for (`on`) aren't matched to the voice until it's placed.
    #[arg(long, value_parser = crate::graphics::read_drawing)]
    #[serde(default)]
    pub drawing: Option<denkocut_motion::Drawing>,
    /// How long it plays, 1 to 20 seconds (default 4).
    #[arg(long)]
    #[serde(default)]
    pub seconds: Option<f64>,
    /// "16x9", "9x16", "1x1" or "4x5": the shape it's drawn for.
    #[arg(long, default_value = "16x9")]
    #[serde(default = "d_target")]
    pub target: String,
    /// Only the frame where everything is on screen.
    #[arg(long)]
    #[serde(default)]
    pub still: bool,
    /// With --still: the frame this many seconds in, instead of the one where everything is on screen. To look at one moment of a build: a step landing, a part arriving.
    #[arg(long)]
    #[serde(default)]
    pub at: Option<f64>,
    /// The pictures' longer side, 64 to 3840 pixels (default 960; never larger than the graphic).
    #[arg(long)]
    #[serde(default)]
    pub size: Option<u32>,
    /// Also one picture of eight moments across its life, side by side over grey (`strip`), to see it come in, hold and leave at a glance.
    #[arg(long)]
    #[serde(default)]
    pub strip: bool,
    /// Instead, one picture of every graphic on the timeline, each where everything is on screen, side by side over grey in the order they play (`sheet`): to check they look like one set. Not with --item or a graphic's --layout.
    #[arg(long)]
    #[serde(default)]
    pub sheet: bool,
}

impl Command for GraphicPreviewCmd {
    const NAME: &'static str = "graphic-preview";
    fn run(self, ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let args = crate::graphics::PreviewArgs {
            item: self.item,
            layout: self.layout.map(|l| l.name().to_string()),
            main: self.main,
            small: self.small,
            icon: self.icon,
            drawing: self.drawing,
            seconds: self.seconds,
            target: self.target,
            still: self.still,
            at: self.at,
            size: self.size,
            strip: self.strip,
        };
        if self.sheet {
            return crate::graphics::sheet(&p, &args);
        }
        crate::graphics::preview(&ctx.tools, &p, &args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{default_targets, Placed, Removal};
    use crate::project::ProjectFile;

    /// A project held in memory (nothing on disk): 30 fps videos with sound.
    fn project(clips: &[(&str, f64)]) -> Project {
        let media = clips
            .iter()
            .map(|(id, duration)| MediaItem {
                id: id.to_string(),
                path: format!("{id}.mp4"),
                fingerprint: String::new(),
                kind: MediaKind::Video,
                starts_left_out: false,
                info: crate::probe::MediaInfo {
                    duration: *duration,
                    has_video: true,
                    has_audio: true,
                    fps: Some(30.0),
                    ..Default::default()
                },
            })
            .collect();
        Project {
            root: PathBuf::from("in-memory"),
            dir: PathBuf::from("in-memory/.denkocut"),
            file: ProjectFile {
                format_version: 1,
                name: "test".into(),
                engine_version: String::new(),
                created: String::new(),
                media,
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        }
    }

    fn cut_out(edit: &mut Edit, media_id: &str, start: f64, end: f64) {
        edit.removed.push(Removal {
            op_id: "p0".into(),
            media_id: media_id.into(),
            start,
            end,
            label: "manual".into(),
            gap: false,
        });
    }

    fn ranges(op: &Operation) -> Vec<(String, f64, f64)> {
        let mut out = Vec::new();
        let mut visit = vec![op.clone()];
        while let Some(op) = visit.pop() {
            match op {
                Operation::Steps { steps, .. } => visit.extend(steps.into_iter().rev()),
                Operation::RemoveRanges { ranges, .. } => {
                    out.extend(ranges.iter().map(|r| ("remove".into(), r.start, r.end)))
                }
                Operation::RestoreRanges { ranges } => {
                    out.extend(ranges.iter().map(|r| ("restore".into(), r.start, r.end)))
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn trimming_a_piece_removes_or_brings_back_footage_on_the_frame_grid() {
        let p = project(&[("m1", 10.0)]);
        let mut edit = Edit::default();
        edit.clips = crate::edit::base_edit(&p.file.media).clips;
        cut_out(&mut edit, "m1", 8.0, 10.0);
        let segs = render::segments(&p, &edit);
        let (op, what) = trim_piece(&p, &edit, &segs, Some(1.0), true, -1.01).unwrap();
        assert_eq!(ranges(&op), vec![("remove".to_string(), 7.0, 8.0)]);
        assert!(what.contains("by -1.00 s"), "{what}");
        let (op, what) = trim_piece(&p, &edit, &segs, Some(1.0), true, 0.5).unwrap();
        assert_eq!(ranges(&op), vec![("restore".to_string(), 8.0, 8.5)]);
        assert!(what.contains("by +0.50 s"), "{what}");
        let (op, _) = trim_piece(&p, &edit, &segs, Some(1.0), false, 0.5).unwrap();
        assert_eq!(ranges(&op), vec![("remove".to_string(), 0.0, 0.5)]);
        // The start of the file: no more footage before it.
        assert!(trim_piece(&p, &edit, &segs, Some(1.0), false, -1.0).is_err());
        assert!(trim_piece(&p, &edit, &segs, None, false, -1.0).is_err());
    }

    #[test]
    fn trimming_a_placed_item_stops_at_the_next_one_unless_rippled() {
        let p = project(&[("m1", 10.0), ("m2", 6.0)]);
        let mut edit = crate::edit::base_edit(&p.file.media[..1]);
        let item = |id: &str, at: f64| Placed {
            id: id.into(),
            track: "v2".into(),
            media_id: "m2".into(),
            at: SourcePoint {
                media_id: "m1".into(),
                time: at,
            },
            src_in: 0.0,
            length: 2.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            duck_db: 0.0,
            speed: 1.0,
            transform: Default::default(),
            keyframes: Vec::new(),
            playback: Default::default(),
            grade: Default::default(),
            graphic: None,
        };
        edit.placed = vec![item("p1", 1.0), item("p2", 4.0)];
        let segs = render::segments(&p, &edit);
        let (op, what) = trim_placed(&p, &edit, &segs, "p1", true, 3.0, false).unwrap();
        let Operation::SetPlaced { length, .. } = op else {
            panic!("{op:?}")
        };
        assert_eq!(length, Some(3.0), "it grows up to where p2 starts");
        assert!(what.contains("+1.00"), "{what}");
        let (op, _) = trim_placed(&p, &edit, &segs, "p1", true, 3.0, true).unwrap();
        let Operation::Steps { steps, .. } = op else {
            panic!("{op:?}")
        };
        assert!(matches!(&steps[1], Operation::MovePlaced { id, .. } if id == "p2"));
    }

    #[test]
    fn slipping_a_piece_shows_later_footage_in_the_same_place() {
        let p = project(&[("m1", 10.0)]);
        let mut edit = crate::edit::base_edit(&p.file.media);
        cut_out(&mut edit, "m1", 0.0, 2.0);
        cut_out(&mut edit, "m1", 8.0, 10.0);
        let segs = render::segments(&p, &edit);
        let (op, what) = slip_piece(&p, &edit, &segs, Some(1.0), 1.0).unwrap();
        assert_eq!(
            ranges(&op),
            vec![
                ("restore".to_string(), 8.0, 9.0),
                ("remove".to_string(), 2.0, 3.0)
            ]
        );
        assert!(what.contains("+1.00"), "{what}");
        // Only two seconds of footage after it.
        let (op, _) = slip_piece(&p, &edit, &segs, Some(1.0), 5.0).unwrap();
        assert_eq!(ranges(&op)[0], ("restore".to_string(), 8.0, 10.0));
    }

    #[test]
    fn speed_and_split_act_on_the_piece_under_the_time() {
        let p = project(&[("m1", 10.0)]);
        let edit = crate::edit::base_edit(&p.file.media);
        let segs = render::segments(&p, &edit);
        let target = piece_ops::target(&edit, &segs, Some(3.0), &None).unwrap();
        let half = piece_ops::SpeedAsk {
            percent: Some(50.0),
            ramp_to: None,
            reverse: None,
            smooth: None,
            keep_pitch: None,
            ripple: true,
        };
        let (op, ..) = piece_ops::speed(&p, &edit, &segs, &target, &half).unwrap();
        assert_eq!(
            op,
            Operation::SetSpeed {
                media_id: "m1".into(),
                start: 0.0,
                end: 10.0,
                speed: 0.5
            }
        );
        let (op, _) = split_piece(&p, &segs, 3.0).unwrap();
        assert!(matches!(op, Operation::Split { at } if at.time == 3.0));
        assert!(
            split_piece(&p, &segs, 0.05).is_err(),
            "too close to the edge"
        );
        assert!(split_piece(&p, &segs, 11.0).is_err(), "past the end");
    }

    fn place_cmd(input: Value) -> Place {
        let mut input = input;
        input["project"] = json!("in-memory");
        serde_json::from_value(input).unwrap()
    }

    #[test]
    fn placing_b_roll_takes_it_out_of_the_main_video_and_anchors_it() {
        let p = project(&[("m1", 10.0), ("m2", 4.0)]);
        let edit = crate::edit::base_edit(&p.file.media);
        let segs = render::segments(&p, &edit);
        let cmd = place_cmd(json!({"media": "m2", "track": "v2", "at": 1.0}));
        let (op, what) = cmd.place_new(&p, &edit, &segs).unwrap();
        let Operation::Place {
            track,
            at,
            length,
            leave_out_of_main,
            ..
        } = op
        else {
            panic!("{op:?}")
        };
        assert_eq!(
            (track.as_str(), length, leave_out_of_main),
            ("v2", 4.0, true)
        );
        assert_eq!((at.media_id.as_str(), at.time), ("m1", 1.0));
        assert_eq!(what, "Placed m2.mp4 on V2");
        let cmd = place_cmd(json!({"media": "m2", "track": "v1", "at": 1.0}));
        let (op, _) = cmd.place_new(&p, &edit, &segs).unwrap();
        assert_eq!(
            op,
            Operation::PlaceInSequence {
                media_id: "m2".into(),
                before: Some("m1".into())
            }
        );
        assert!(place_cmd(json!({"track": "v1"}))
            .place_new(&p, &edit, &segs)
            .is_err());
    }

    #[test]
    fn moving_a_placed_item_keeps_it_off_the_main_video() {
        let p = project(&[("m1", 10.0), ("m2", 4.0)]);
        let mut edit = crate::edit::base_edit(&p.file.media[..1]);
        edit.placed.push(Placed {
            id: "p1".into(),
            track: "v2".into(),
            media_id: "m2".into(),
            at: SourcePoint {
                media_id: "m1".into(),
                time: 1.0,
            },
            src_in: 0.0,
            length: 2.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            duck_db: 0.0,
            speed: 1.0,
            transform: Default::default(),
            keyframes: Vec::new(),
            playback: Default::default(),
            grade: Default::default(),
            graphic: None,
        });
        let segs = render::segments(&p, &edit);
        let cmd = place_cmd(json!({"move": "p1", "track": "new", "at": 5.0}));
        let (op, _) = cmd.move_placed(&p, &edit, &segs, "p1").unwrap();
        assert_eq!(
            op,
            Operation::MovePlaced {
                id: "p1".into(),
                track: "v3".into(),
                new_track: true,
                at: SourcePoint {
                    media_id: "m1".into(),
                    time: 5.0
                }
            }
        );
        let to_v1 = place_cmd(json!({"move": "p1", "track": "v1"}));
        assert!(to_v1.move_placed(&p, &edit, &segs, "p1").is_err());
        let to_sound = place_cmd(json!({"move": "p1", "track": "a2"}));
        assert!(to_sound.move_placed(&p, &edit, &segs, "p1").is_err());
    }

    #[test]
    fn every_command_has_an_object_schema_and_description() {
        let list = list();
        assert!(list.len() >= 19);
        for c in &list {
            assert_eq!(c.input_schema["type"], "object", "{} schema", c.name);
            assert!(!c.description.is_empty(), "{} needs a description", c.name);
            assert!(
                c.input_schema.get("$defs").is_none(),
                "{} schema should be flat",
                c.name
            );
            let props = c.input_schema["properties"].as_object().unwrap();
            for (name, prop) in props {
                assert!(
                    prop.get("description").and_then(Value::as_str).is_some(),
                    "{}.{name} needs a description",
                    c.name
                );
            }
        }
        let names: Vec<&str> = list.iter().map(|c| c.name).collect();
        assert!(
            names.contains(&"cut") && names.contains(&"export") && names.contains(&"transcript")
        );
    }

    #[test]
    fn options_with_fixed_values_list_them_in_the_schema() {
        let list = list();
        let prop = |cmd: &str, field: &str| {
            list.iter().find(|c| c.name == cmd).unwrap().input_schema["properties"][field].clone()
        };
        assert_eq!(prop("trim", "edge")["enum"], json!(["start", "end"]));
        assert_eq!(
            prop("track", "action")["enum"],
            json!(["add", "remove", "set"])
        );
        assert_eq!(
            prop("render", "captions")["enum"],
            json!(["burn", "srt", "both", "none"])
        );
        assert_eq!(
            prop("transition", "kind")["enum"],
            json!(["dissolve", "black", "white", "wipe", "push", "none"])
        );
        let side: SideCmd =
            serde_json::from_value(json!({"project": "x", "side": "both"})).unwrap();
        assert_eq!(side.side, SideChoice::Both);
    }

    #[test]
    fn schemas_leave_out_what_tells_an_agent_nothing() {
        let list = list();
        for c in &list {
            let text = c.input_schema.to_string();
            assert!(!text.contains(r#""null""#), "{} still says null", c.name);
            assert!(!text.contains(r#""default":null"#), "{}", c.name);
            assert!(!text.contains(r#""format":"double""#), "{}", c.name);
        }
        let prop = |cmd: &str, field: &str| {
            list.iter().find(|c| c.name == cmd).unwrap().input_schema["properties"][field].clone()
        };
        assert_eq!(
            prop("cut", "from"),
            json!({"description": "Start time in seconds (with --media).", "type": "number"})
        );
        let engine = prop("transcribe", "engine");
        assert!(engine.get("anyOf").is_none());
        assert_eq!(engine["oneOf"][0]["const"], "whisper");
        assert!(engine["description"]
            .as_str()
            .unwrap()
            .contains("The speech engine"));
        assert!(list
            .iter()
            .any(|c| c.input_schema.to_string().contains(r#""default":"16x9""#)));
    }

    #[test]
    fn word_ids_parse() {
        assert_eq!(parse_word_id("m1.w12").unwrap(), ("m1".to_string(), 12));
        assert!(parse_word_id("m1-12").is_err());
    }

    #[test]
    fn unknown_command_and_bad_input_are_errors() {
        let ctx = Ctx {
            tools: Tools::default(),
            author: Author::agent("test"),
            progress: Arc::new(|_| {}),
            auto_apply: None,
        };
        assert!(run_json("nope", json!({}), &ctx).is_err());
        assert!(run_json("cut", json!({"project": 5}), &ctx).is_err());
    }

    #[test]
    fn small_fixes_are_pause_and_filler_cuts_only() {
        let cut = |label: &str| Operation::RemoveRanges {
            ranges: Vec::new(),
            label: label.into(),
        };
        assert!(AutoApply::Small.covers(&cut("pause")));
        assert!(AutoApply::Small.covers(&cut("filler")));
        assert!(!AutoApply::Small.covers(&cut("manual")));
        assert!(!AutoApply::Small.covers(&Operation::RestoreRanges { ranges: Vec::new() }));
        assert!(AutoApply::All.covers(&cut("manual")));
    }
}
