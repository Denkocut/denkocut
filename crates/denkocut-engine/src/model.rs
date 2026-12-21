use serde::{Deserialize, Serialize};

use crate::probe::MediaInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

impl MediaKind {
    /// "video", "audio" or "image".
    pub fn name(self) -> &'static str {
        match self {
            MediaKind::Video => "video",
            MediaKind::Audio => "audio",
            MediaKind::Image => "image",
        }
    }
}

/// Footage is never copied.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItem {
    /// Short stable id: "m1", "m2", ...
    pub id: String,
    /// Path relative to the project's folder (forward slashes), or absolute.
    pub path: String,
    /// Content fingerprint, used to notice when a file changes.
    pub fingerprint: String,
    pub kind: MediaKind,
    pub info: MediaInfo,
    /// A video added with `--leave-out`: it starts out of the main video
    /// and joins it only when placed there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_left_out: bool,
}

/// One transcribed word with its timing in the source file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    /// "m1.w12": media id plus the word's index.
    pub id: String,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transcript {
    pub media_id: String,
    pub language: Option<String>,
    /// Model file used, e.g. "ggml-small.bin".
    pub model: String,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeRange {
    pub media_id: String,
    pub start: f64,
    pub end: f64,
}

/// A moment in a source file. Things laid over the main video (B-roll,
/// sound, music) are anchored to one, so they stay with their words when
/// the edit around them changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourcePoint {
    pub media_id: String,
    pub time: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    Video,
    /// Only in older projects, from before the Captions track was dropped:
    /// it's left out when an edit is read. Captions have their own settings.
    Captions,
    Audio,
}

/// A track on the timeline. V1 (the main video) and A1 (its sound) always
/// exist; overlay video tracks (V2, V3, ...) and sound tracks (A2, A3, ...)
/// can be added and removed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// "v1", "v2", "a1", "a2", ...
    pub id: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub locked: bool,
}

impl Track {
    pub fn new(id: &str) -> Self {
        let kind = match id.chars().next() {
            Some('v') => TrackKind::Video,
            Some('c') => TrackKind::Captions,
            _ => TrackKind::Audio,
        };
        Self {
            id: id.to_string(),
            kind,
            hidden: false,
            muted: false,
            locked: false,
        }
    }

    pub fn number(&self) -> u32 {
        self.id.get(1..).and_then(|n| n.parse().ok()).unwrap_or(0)
    }

    /// V1 and A1 belong to the main video and can't be removed.
    pub fn is_main(&self) -> bool {
        matches!(self.id.as_str(), "v1" | "a1")
    }

    /// The name the timeline shows beside the id of a default track.
    pub fn label(&self) -> &'static str {
        match self.id.as_str() {
            "v1" => "Main",
            "v2" => "Overlay",
            "a1" => "Voice",
            "a2" => "Music",
            _ => "",
        }
    }

    /// What it takes (media kind names): pictures on video tracks (only
    /// videos on V1), sound on audio tracks other than A1, which carries the
    /// main video's sound.
    pub fn accepts(&self) -> &'static [&'static str] {
        match (self.kind, self.id.as_str()) {
            (TrackKind::Video, "v1") => &["video"],
            (TrackKind::Video, _) => &["video", "image"],
            (TrackKind::Audio, "a1") => &[],
            (TrackKind::Audio, _) => &["audio"],
            (TrackKind::Captions, _) => &[],
        }
    }
}

pub fn default_tracks() -> Vec<Track> {
    ["v2", "v1", "a1", "a2"]
        .iter()
        .map(|id| Track::new(id))
        .collect()
}

/// A clip, still or sound placed on a track above or below the main video.
/// Its id is the id of the proposal that placed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub id: String,
    pub track: String,
    pub media_id: String,
    /// The moment of the main video it starts on.
    pub at: SourcePoint,
    /// Where in its own file it starts, in seconds.
    #[serde(default)]
    pub src_in: f64,
    /// How long it plays, in seconds.
    pub length: f64,
    /// Volume change for sound, in dB.
    #[serde(default)]
    pub gain_db: f64,
    /// A sound's fade up from silence at its start, in seconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: f64,
    /// A sound's fade down to silence before it stops playing, in seconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: f64,
    /// How far a sound dips while the main video's words play, in dB
    /// (negative; 0 doesn't dip). See duck.rs.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub duck_db: f64,
    /// Playback speed: 0.5 plays at half speed. It uses `length * speed`
    /// seconds of its file.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f64,
    #[serde(default, skip_serializing_if = "Transform::is_default")]
    pub transform: Transform,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<ItemKeyframe>,
    #[serde(default, skip_serializing_if = "Playback::is_default")]
    pub playback: Playback,
    #[serde(default, skip_serializing_if = "crate::grade::Grade::is_default")]
    pub grade: crate::grade::Grade,
    /// A graphic drawn by the app (graphics.rs) instead of a media file;
    /// its `media_id` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphic: Option<Box<crate::graphics::Graphic>>,
}

fn one() -> f64 {
    1.0
}

fn is_one(x: &f64) -> bool {
    (x - 1.0).abs() < 1e-9
}

/// A stretch of a source clip that plays at another speed in the main video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedRange {
    pub media_id: String,
    pub start: f64,
    pub end: f64,
    pub speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Picture,
    Sound,
}

/// A stretch of a source clip whose picture is blanked or whose sound is
/// silenced, while the other side keeps playing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SideOff {
    pub side: Side,
    pub media_id: String,
    pub start: f64,
    pub end: f64,
}

/// A transition on a cut of the main video, kept against the first moment
/// after the cut. `kind` is "dissolve" or "dip" (to black).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub at: SourcePoint,
    pub kind: String,
    pub duration: f64,
}

/// The sound at one cut of the main video, kept against the cut's two
/// moments: `from` (where the piece before it ends) and `to` (where the
/// piece after it starts). `kind` is "j" (the next sound starts `seconds`
/// early, under the end of the picture before) or "l" (the sound before
/// carries on `seconds` under the next picture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioJoin {
    pub from: SourcePoint,
    pub to: SourcePoint,
    pub kind: String,
    pub seconds: f64,
}

/// Footage of `media_id` from `start` to `end` (seconds of its file),
/// spliced into the main video at the moment `at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Splice {
    pub at: SourcePoint,
    pub media_id: String,
    pub start: f64,
    pub end: f64,
}

/// Footage spliced into the main video. Its id is the proposal's id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    pub id: String,
    pub at: SourcePoint,
    pub media_id: String,
    pub start: f64,
    pub end: f64,
    /// Stretches of it cut after it was spliced in. A cut made before
    /// doesn't reach it: splicing in footage cut elsewhere brings it back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cut: Vec<InsertCut>,
}

/// A stretch cut from spliced-in footage, seconds of its file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InsertCut {
    pub start: f64,
    pub end: f64,
    /// Black and silence of the same length are left in its place.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gap: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioSettings {
    /// A sound crossfade this many frames long at every cut (0 is off: a
    /// short fade on each side). Unset takes the project's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossfade_frames: Option<u32>,
    /// Holes in a clip's room (gaps, freeze frames, silenced stretches)
    /// play silence instead of its room tone (room_tone.rs).
    #[serde(default, skip_serializing_if = "is_false")]
    pub room_tone_off: bool,
}

/// A marker on a moment of the main video. Its id is the proposal's id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: String,
    pub at: SourcePoint,
    pub label: String,
}

/// The part of a picture cut off each edge, in percent of its width (left,
/// right) or height (top, bottom). The rest keeps its place in the frame.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    #[serde(default)]
    pub left: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub bottom: f64,
}

/// Where and how a picture sits in the frame. The defaults leave it as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Moves it right (positive) or left, in percent of the frame's width:
    /// 0 is centred, 100 one whole frame to the right.
    #[serde(default)]
    pub x: f64,
    /// Moves it down (positive) or up, in percent of the frame's height.
    #[serde(default)]
    pub y: f64,
    /// Size in percent: 100 is as it is.
    #[serde(default = "hundred")]
    pub scale: f64,
    /// Clockwise turn in degrees, around the picture's centre.
    #[serde(default)]
    pub rotation: f64,
    /// 0 (invisible) to 100 (solid).
    #[serde(default = "hundred")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "is_no_crop")]
    pub crop: Crop,
    /// How a placed picture mixes with what's under it: "normal",
    /// "multiply", "screen", "overlay", "soft-light", "add" or "difference".
    #[serde(default = "d_blend")]
    pub blend: String,
}

fn hundred() -> f64 {
    100.0
}

fn d_blend() -> String {
    "normal".into()
}

fn is_no_crop(c: &Crop) -> bool {
    c == &Crop::default()
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 100.0,
            rotation: 0.0,
            opacity: 100.0,
            crop: Crop::default(),
            blend: d_blend(),
        }
    }
}

impl Transform {
    pub fn is_default(&self) -> bool {
        self == &Transform::default()
    }
}

/// Transform values to change; those left out keep their value. A keyframe
/// holds the ones it animates (x, y, scale, rotation, opacity).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TransformValues {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_left: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_right: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_bottom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<String>,
}

impl TransformValues {
    pub fn is_empty(&self) -> bool {
        self == &TransformValues::default()
    }
}

/// A keyframe of the main video: transform values at a source moment, so it
/// moves with its words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub at: SourcePoint,
    pub values: TransformValues,
}

/// A keyframe of a placed item: transform values `offset` seconds after
/// the item starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemKeyframe {
    pub offset: f64,
    pub values: TransformValues,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playback {
    /// Backwards, picture and sound.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse: bool,
    /// Speed (1 is normal) the piece ramps to by its end, from its own
    /// speed at its start, in 8 steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_to: Option<f64>,
    /// Slow motion with frames made in between (motion interpolation).
    #[serde(default, skip_serializing_if = "is_false")]
    pub smooth: bool,
    /// Sound at another speed keeps its pitch (false: it gets higher or
    /// lower, like a tape).
    #[serde(default = "d_keep_pitch", skip_serializing_if = "is_true")]
    pub keep_pitch: bool,
}

fn d_keep_pitch() -> bool {
    true
}

fn is_true(x: &bool) -> bool {
    *x
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            reverse: false,
            ramp_to: None,
            smooth: false,
            keep_pitch: true,
        }
    }
}

impl Playback {
    pub fn is_default(&self) -> bool {
        self == &Playback::default()
    }
}

/// How a stretch of a source clip looks and sounds in the main video:
/// its transform, volume and playback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PieceLook {
    pub media_id: String,
    pub start: f64,
    pub end: f64,
    #[serde(default, skip_serializing_if = "Transform::is_default")]
    pub transform: Transform,
    /// Volume change in dB.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Playback::is_default")]
    pub playback: Playback,
    #[serde(default, skip_serializing_if = "crate::grade::Grade::is_default")]
    pub grade: crate::grade::Grade,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

/// A clip whose sound plays cleaned up (voice.rs): `clean` is "noise" or
/// "voice", `strength` "light" or "strong" (none: strong, as cleanups were
/// before strengths).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceClean {
    pub media_id: String,
    /// "noise", "voice", or "off" when only Tone or Even out is on.
    pub clean: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<String>,
    /// Tone ("auto") and Even out ("light" or "medium"), voice_shape.rs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub even: Option<String>,
}

impl VoiceClean {
    pub fn light(&self) -> bool {
        self.strength.as_deref() == Some("light")
    }
}

/// A clip's own sound settings, wherever it plays: its level in dB (added
/// to each piece's volume) and the one channel it keeps ("left" or "right",
/// played on both speakers; none keeps both).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipSound {
    pub media_id: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub level_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// A still of one frame held in the main video for `seconds`, at the moment
/// `at`. Its id is the proposal's id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Freeze {
    pub id: String,
    pub at: SourcePoint,
    pub seconds: f64,
}

/// A placed item given a new anchor as part of another change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reanchor {
    pub id: String,
    pub at: SourcePoint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Operation {
    RemoveRanges {
        ranges: Vec<TimeRange>,
        label: String,
    },
    RestoreRanges {
        ranges: Vec<TimeRange>,
    },
    SetClipEnabled {
        media_id: String,
        enabled: bool,
    },
    SetClipBounds {
        media_id: String,
        start: f64,
        end: f64,
    },
    SetClipOrder {
        order: Vec<String>,
    },
    /// Fields left out keep their current value.
    SetCaptions {
        enabled: Option<bool>,
        style: Option<String>,
        max_words: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<String>,
        /// 0 is automatic, or 1 or 2.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        case: Option<String>,
        /// Text size in percent of the default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        highlight_word: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        highlight_color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        follow_transcript: Option<bool>,
        /// Burned into horizontal video too.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        horizontal: Option<bool>,
        /// Where captions sit on horizontal video (`CaptionSettings`); 0
        /// goes back to `position`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place_horizontal: Option<f64>,
        /// The same for vertical video.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place_vertical: Option<f64>,
        /// The boxed style's box and text colours (`CaptionSettings`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        box_color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        box_text_color: Option<String>,
        /// The colour of words marked for emphasis (`CaptionSettings`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emphasis_color: Option<String>,
        /// "default" or "brand" (`CaptionSettings`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
    },
    /// Mark words (their ids) for emphasis in captions, or take the marks
    /// away (`on: false`).
    SetEmphasis {
        words: Vec<String>,
        on: bool,
    },
    /// End a caption after a word (`kind` "end"), keep the words either side
    /// of it in one caption ("join"), or (`None`) let the captions fall as
    /// they would.
    SetCaptionBreak {
        word: String,
        kind: Option<String>,
    },
    /// Show other text on one caption, or (`text: None`) go back to the
    /// transcript's words. The caption is the one made of `words` (their
    /// ids, as it was when the text was written); `at` is the moment its
    /// first word starts.
    SetCaptionText {
        at: SourcePoint,
        words: Vec<String>,
        text: Option<String>,
    },
    /// Spell one word of a transcript another way (a name misheard), or
    /// (`text: None`) go back to what was heard. The word is the one of
    /// `media_id` starting at `start` (seconds of the file), so it stays
    /// put when the clip is transcribed again; `was` is its text before.
    SetWordText {
        media_id: String,
        start: f64,
        was: String,
        text: Option<String>,
    },
    /// Put a clip, still or sound on a track, starting at a moment of the
    /// main video. `new_track` adds the track first.
    Place {
        track: String,
        #[serde(default)]
        new_track: bool,
        media_id: String,
        at: SourcePoint,
        #[serde(default)]
        src_in: f64,
        length: f64,
        #[serde(default)]
        gain_db: f64,
        /// The video was in the main sequence too: leave it out there, so
        /// B-roll doesn't also play inside the main video.
        #[serde(default)]
        leave_out_of_main: bool,
        /// Placed items anchored inside that video, moved to the next kept
        /// moment so they don't vanish with it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reanchor: Vec<Reanchor>,
    },
    MovePlaced {
        id: String,
        track: String,
        #[serde(default)]
        new_track: bool,
        at: SourcePoint,
    },
    Unplace {
        id: String,
    },
    /// Put a video into the main sequence (V1), before another clip or at the end.
    PlaceInSequence {
        media_id: String,
        before: Option<String>,
    },
    AddTrack {
        id: String,
    },
    /// Remove a track and everything placed on it.
    RemoveTrack {
        id: String,
    },
    SetTrack {
        id: String,
        hidden: Option<bool>,
        muted: Option<bool>,
        locked: Option<bool>,
    },
    /// Several changes made as one (a trim, a slip, closing gaps), so they
    /// are reviewed, applied and undone together.
    Steps {
        label: String,
        steps: Vec<Operation>,
    },
    Split {
        at: SourcePoint,
    },
    /// Take a split point away, so the pieces either side play as one.
    Join {
        at: SourcePoint,
    },
    /// Split something placed `offset` seconds after its start. The second
    /// part gets this proposal's id and starts at `at`.
    SplitPlaced {
        id: String,
        offset: f64,
        at: SourcePoint,
    },
    /// Play a stretch of a source clip in the main video at another speed
    /// (1 puts it back to normal).
    SetSpeed {
        media_id: String,
        start: f64,
        end: f64,
        speed: f64,
    },
    SetPlaced {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<SourcePoint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        src_in: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gain_db: Option<f64>,
    },
    /// Blank the picture or silence the sound of stretches of the main
    /// video (`off: true`), or bring it back (`off: false`).
    SetSide {
        side: Side,
        ranges: Vec<TimeRange>,
        off: bool,
    },
    /// Add (or replace) a transition on a cut of the main video.
    AddTransition {
        at: SourcePoint,
        kind: String,
        duration: f64,
    },
    RemoveTransition {
        at: SourcePoint,
    },
    /// Add a marker; its id is this proposal's id.
    AddMarker {
        at: SourcePoint,
        label: String,
    },
    RemoveMarker {
        id: String,
    },
    /// Remove footage from the main video but leave black and silence of
    /// the same length in its place.
    RemoveWithGap {
        ranges: Vec<TimeRange>,
    },
    CloseGap {
        ranges: Vec<TimeRange>,
    },
    /// Splice footage into the main video at a moment; its id is this
    /// proposal's id.
    Insert {
        insert: Splice,
    },
    /// Remove stretches of the main video (and footage spliced in earlier)
    /// and splice other footage in their place, as one change.
    ReplaceRange {
        remove: Vec<TimeRange>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove_inserts: Vec<String>,
        insert: Splice,
    },
    RemoveInsert {
        id: String,
    },
    /// The sound at a cut: "straight" (as cut), "j" or "l".
    SetAudioJoin {
        from: SourcePoint,
        to: SourcePoint,
        kind: String,
        seconds: f64,
    },
    /// A sound crossfade this many frames long at every cut (0 is off).
    SetAudio {
        crossfade_frames: u32,
    },
    /// Fill holes in a clip's room with its room tone (on) or leave them
    /// silent (off).
    SetRoomTone {
        on: bool,
    },
    /// Change where and how a picture sits in the frame: a stretch of the
    /// main video (`range`) or a placed item (`item`). `values` left out
    /// keep their value. With `key_at` (a moment of the main video) or
    /// `key_offset` (seconds into the item) they make a keyframe there
    /// instead, or `remove_key` takes that keyframe away (with `only`, just
    /// those of its values: "x", "y", "scale", "rotation", "opacity"; it
    /// goes when it holds none). `reset` puts the values back to the
    /// defaults first, `clear_keys` takes every keyframe away first.
    SetTransform {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<TimeRange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        #[serde(default, skip_serializing_if = "TransformValues::is_empty")]
        values: Box<TransformValues>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_at: Option<SourcePoint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "is_false")]
        remove_key: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        only: Vec<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        reset: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        clear_keys: bool,
    },
    /// Change the volume of a stretch of the main video (`range`) or of a
    /// placed item (`item`), in dB (0 is as recorded), and a placed sound's
    /// fades (seconds) and dip under speech (`duck_db`, dB; 0 is off). Left
    /// out keeps them.
    SetGain {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<TimeRange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        db: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_in: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fade_out: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duck_db: Option<f64>,
    },
    SetPlayback {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<TimeRange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        playback: Playback,
    },
    /// Hold the frame at `at` for `seconds` in the main video; its id is
    /// this proposal's id. A freeze already at that moment takes the new
    /// length.
    InsertFreeze {
        at: SourcePoint,
        seconds: f64,
    },
    /// Change the colour grade of a stretch of the main video (`range`),
    /// of every piece of a clip (`media`), or of a placed picture (`item`).
    /// The values given in `grade` change, the others keep theirs; `reset`
    /// puts the whole grade back to as shot first.
    SetGrade {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<TimeRange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        #[serde(default)]
        grade: Box<crate::grade::GradeChange>,
        #[serde(default, skip_serializing_if = "is_false")]
        reset: bool,
    },
    /// Put a graphic on a video track at a moment of the main video, or
    /// (`item`) change a graphic already placed, which keeps its id.
    PlaceGraphic {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        track: String,
        #[serde(default)]
        new_track: bool,
        at: SourcePoint,
        graphic: Box<crate::graphics::Graphic>,
    },
    /// The project's graphics style: "editorial", "punchy", "clean",
    /// "brand" or "video" (a look made for this video, from `look`). Placed
    /// graphics are drawn from it.
    SetGraphicsStyle {
        style: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        look: Option<crate::graphics::LookParts>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ground: Option<denkocut_motion::Ground>,
    },
    /// Clean up a clip's sound: "noise" (steady noise out), "voice" (that,
    /// and its sound well down between words) or "off"; and its Tone
    /// ("auto") and Even out ("light" or "medium"), none for off.
    SetVoice {
        media_id: String,
        clean: String,
        /// "light" or "strong"; none is strong.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        even: Option<String>,
    },
    /// A clip's level (dB, 0 as recorded) and the channel it keeps ("left",
    /// "right", or none for both), wherever it plays.
    SetClipSound {
        media_id: String,
        #[serde(default)]
        level_db: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
    },
}

impl Operation {
    /// Operations a format-1 engine can't read; recording one moves the
    /// project to format 2.
    pub fn needs_format_2(&self) -> bool {
        match self {
            Operation::RemoveRanges { .. }
            | Operation::RestoreRanges { .. }
            | Operation::SetClipEnabled { .. }
            | Operation::SetClipBounds { .. }
            | Operation::SetClipOrder { .. } => false,
            // Format 1 knew the bold and clean styles, on or off and words
            // per caption, and nothing else.
            Operation::SetCaptions {
                style,
                position,
                lines,
                case,
                size,
                highlight_word,
                highlight_color,
                follow_transcript,
                horizontal,
                place_horizontal,
                place_vertical,
                box_color,
                box_text_color,
                emphasis_color,
                font,
                ..
            } => {
                !style.as_deref().is_none_or(|s| s == "bold" || s == "clean")
                    || position.is_some()
                    || lines.is_some()
                    || case.is_some()
                    || size.is_some()
                    || highlight_word.is_some()
                    || highlight_color.is_some()
                    || follow_transcript.is_some()
                    || horizontal.is_some()
                    || place_horizontal.is_some()
                    || place_vertical.is_some()
                    || box_color.is_some()
                    || box_text_color.is_some()
                    || emphasis_color.is_some()
                    || font.is_some()
            }
            _ => true,
        }
    }

    /// The tracks this change alters in `edit`, so a lock on any of them
    /// refuses it, whether it's being proposed, applied or undone. Changes to
    /// the main video's footage count as V1. A change to nothing but a
    /// track's lock is never refused: that's how a track is unlocked.
    pub fn tracks_touched(&self, edit: &Edit) -> Vec<String> {
        let track_of = |id: &str| {
            edit.placed
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.track.clone())
        };
        let touched: Vec<String> = match self {
            Operation::RemoveRanges { .. }
            | Operation::RestoreRanges { .. }
            | Operation::SetClipEnabled { .. }
            | Operation::SetClipBounds { .. }
            | Operation::SetClipOrder { .. }
            | Operation::PlaceInSequence { .. }
            | Operation::Split { .. }
            | Operation::Join { .. }
            | Operation::SetSpeed { .. }
            | Operation::SetSide { .. }
            | Operation::AddTransition { .. }
            | Operation::RemoveTransition { .. }
            | Operation::RemoveWithGap { .. }
            | Operation::CloseGap { .. }
            | Operation::Insert { .. }
            | Operation::ReplaceRange { .. }
            | Operation::RemoveInsert { .. } => vec!["v1".into()],
            Operation::SetAudioJoin { .. }
            | Operation::SetAudio { .. }
            | Operation::SetRoomTone { .. }
            | Operation::SetVoice { .. }
            | Operation::SetClipSound { .. } => {
                vec!["a1".into()]
            }
            Operation::InsertFreeze { .. } => vec!["v1".into()],
            Operation::SetTransform { item, .. } | Operation::SetPlayback { item, .. } => {
                match item {
                    Some(id) => track_of(id).into_iter().collect(),
                    None => vec!["v1".into()],
                }
            }
            Operation::SetGrade { item, .. } => match item {
                Some(id) => track_of(id).into_iter().collect(),
                None => vec!["v1".into()],
            },
            Operation::SetGain { item, .. } => match item {
                Some(id) => track_of(id).into_iter().collect(),
                None => vec!["a1".into()],
            },
            Operation::PlaceGraphic { item, track, .. } => item
                .as_deref()
                .and_then(track_of)
                .into_iter()
                .chain([track.clone()])
                .collect(),
            // Restyling changes every graphic, on whichever track it is.
            Operation::SetGraphicsStyle { .. } => edit
                .placed
                .iter()
                .filter(|p| p.graphic.is_some())
                .map(|p| p.track.clone())
                .collect(),
            Operation::Place {
                track,
                leave_out_of_main,
                reanchor,
                ..
            } => {
                let mut tracks = vec![track.clone()];
                if *leave_out_of_main {
                    tracks.push("v1".into());
                }
                tracks.extend(reanchor.iter().filter_map(|r| track_of(&r.id)));
                tracks
            }
            Operation::MovePlaced { id, track, .. } => {
                track_of(id).into_iter().chain([track.clone()]).collect()
            }
            Operation::Unplace { id }
            | Operation::SplitPlaced { id, .. }
            | Operation::SetPlaced { id, .. } => track_of(id).into_iter().collect(),
            Operation::RemoveTrack { id } => vec![id.clone()],
            Operation::SetTrack {
                id, hidden, muted, ..
            } => {
                if hidden.is_none() && muted.is_none() {
                    Vec::new()
                } else {
                    vec![id.clone()]
                }
            }
            Operation::Steps { steps, .. } => {
                steps.iter().flat_map(|s| s.tracks_touched(edit)).collect()
            }
            Operation::SetCaptions { .. }
            | Operation::SetCaptionText { .. }
            | Operation::SetEmphasis { .. }
            | Operation::SetCaptionBreak { .. }
            | Operation::SetWordText { .. }
            | Operation::AddTrack { .. }
            | Operation::AddMarker { .. }
            | Operation::RemoveMarker { .. } => Vec::new(),
        };
        let mut unique: Vec<String> = Vec::new();
        for t in touched {
            if !unique.contains(&t) {
                unique.push(t);
            }
        }
        unique
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthorKind {
    Human,
    Agent,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Author {
    pub kind: AuthorKind,
    pub name: String,
}

impl Author {
    pub fn human() -> Self {
        Self {
            kind: AuthorKind::Human,
            name: "you".into(),
        }
    }

    pub fn agent(name: impl Into<String>) -> Self {
        Self {
            kind: AuthorKind::Agent,
            name: name.into(),
        }
    }

    /// Parse "human", "agent" or "agent:<name>".
    pub fn parse(text: &str) -> Self {
        match text.split_once(':') {
            Some(("agent", name)) if !name.is_empty() => Self::agent(name),
            Some(("human", name)) if !name.is_empty() => Self {
                kind: AuthorKind::Human,
                name: name.into(),
            },
            _ if text == "human" => Self::human(),
            _ => Self::agent("agent"),
        }
    }
}

/// One line of `history.jsonl`. The history is append-only: decisions about a
/// proposal are new events, never edits to old ones.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Propose {
        id: String,
        time: String,
        author: Author,
        reason: String,
        /// Boxed: the biggest operations would otherwise size every event.
        operation: Box<Operation>,
    },
    Apply {
        id: String,
        time: String,
        author: Author,
    },
    Reject {
        id: String,
        time: String,
        author: Author,
    },
    Undo {
        id: String,
        time: String,
        author: Author,
    },
    /// A new version (`id`, e.g. "alt1"): a copy of version `from` as it
    /// stood at this line, edited on its own from here on. In format 4 it
    /// copies the first `lines` lines of `from`'s history instead, and is a
    /// line of the new version itself, so it reads the same on every
    /// computer whatever order their histories hold the versions in.
    Fork {
        id: String,
        time: String,
        author: Author,
        name: String,
        from: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<usize>,
    },
    NameVersion {
        id: String,
        time: String,
        author: Author,
        name: String,
    },
}

impl Event {
    /// The proposal it's about, or the version for `fork` and `name_version`.
    pub fn id(&self) -> &str {
        match self {
            Event::Propose { id, .. }
            | Event::Apply { id, .. }
            | Event::Reject { id, .. }
            | Event::Undo { id, .. }
            | Event::Fork { id, .. }
            | Event::NameVersion { id, .. } => id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProposalStatus {
    Proposed,
    Applied,
    Rejected,
    Undone,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposalView {
    pub id: String,
    pub status: ProposalStatus,
    pub author: Author,
    pub reason: String,
    /// One-line description, e.g. "Remove 12 pauses (8.4 s)".
    pub summary: String,
    pub seconds_removed: f64,
    pub operation: Operation,
    pub proposed_at: String,
    /// Who last applied, rejected or undid it; left out while it waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<Author>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipUse {
    pub media_id: String,
    pub start: f64,
    pub end: f64,
    pub enabled: bool,
}

/// A span of footage removed by an applied proposal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Removal {
    pub op_id: String,
    pub media_id: String,
    pub start: f64,
    pub end: f64,
    pub label: String,
    /// Black and silence of the same length are left in its place.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gap: bool,
}

fn is_false(x: &bool) -> bool {
    !x
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptionSettings {
    pub enabled: bool,
    /// "outline" (bold with a thin dark outline and a soft shadow, the
    /// default), "shadow" (bold with a wide soft shadow, no outline) or
    /// "boxed" (on a box), "highlight" (the outline, with the spoken word
    /// lit) or "keywords" (the outline, with a number or a name picked out
    /// now and then). Older projects may hold "bold" (shown as "outline")
    /// and "clean" or "minimal" (shown as "shadow").
    pub style: String,
    /// Words per caption on vertical video; horizontal video shows up to twice as many.
    pub max_words: u32,
    /// "under-face" (vertical video: a little under the face, else at the
    /// bottom), "bottom" or "top"; older projects may hold "middle".
    #[serde(default = "d_position")]
    pub position: String,
    /// Lines per caption: 0 (automatic: wrap when too wide), 1 or 2.
    #[serde(default)]
    pub lines: u32,
    /// "spoken" (as transcribed) or "upper".
    #[serde(default = "d_case")]
    pub case: String,
    /// Text size in percent of the default (50 to 200).
    #[serde(default = "d_size")]
    pub size: u32,
    /// Colour the word being spoken.
    #[serde(default)]
    pub highlight_word: bool,
    /// "yellow", "white", "green" or "cyan".
    #[serde(default = "d_highlight_color")]
    pub highlight_color: String,
    /// When a caption's words change, its written text gives way to the
    /// transcript's words again (false keeps the written text).
    #[serde(default = "d_true")]
    pub follow_transcript: bool,
    /// Burned into horizontal (16:9) video too. Vertical video shows them
    /// whenever captions are on; with this off, horizontal video keeps only
    /// the SRT file.
    #[serde(default = "d_true")]
    pub horizontal: bool,
    /// Where captions sit on horizontal video, set by dragging them in the
    /// preview: their middle, in percent of the frame's height from the top
    /// (5 to 95). 0 follows `position`, and faces move them as usual; a
    /// place set by hand stays put.
    #[serde(default)]
    pub place_horizontal: f64,
    /// The same for vertical video (taller than wide: 9:16 and 4:5).
    #[serde(default)]
    pub place_vertical: f64,
    /// The "boxed" style's box: "#rrggbb", or "#rrggbbaa" to see through it.
    #[serde(default = "d_box_color")]
    pub box_color: String,
    /// The "boxed" style's text: "#rrggbb" or "#rrggbbaa".
    #[serde(default = "d_box_text_color")]
    pub box_text_color: String,
    /// Words marked for emphasis (`Edit::emphasis`) in "#rrggbb"; empty: the
    /// brand kit's accent, else yellow.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub emphasis_color: String,
    /// "default" or "brand" (the brand kit's font, when it has one).
    #[serde(default = "d_font")]
    pub font: String,
}

fn d_font() -> String {
    "default".into()
}

fn d_box_color() -> String {
    "#000000a6".into()
}
fn d_box_text_color() -> String {
    "#ffffff".into()
}
fn d_position() -> String {
    "under-face".into()
}
fn d_case() -> String {
    "spoken".into()
}
fn d_size() -> u32 {
    100
}
fn d_highlight_color() -> String {
    "yellow".into()
}
fn d_true() -> bool {
    true
}

impl Default for CaptionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            style: "outline".into(),
            max_words: 4,
            position: d_position(),
            lines: 0,
            case: d_case(),
            size: d_size(),
            highlight_word: false,
            highlight_color: d_highlight_color(),
            follow_transcript: true,
            horizontal: true,
            place_horizontal: 0.0,
            place_vertical: 0.0,
            box_color: d_box_color(),
            box_text_color: d_box_text_color(),
            emphasis_color: String::new(),
            font: d_font(),
        }
    }
}

/// A transcript word spelled another way: the word of `media_id` that starts
/// at `start` (within 50 ms) reads `text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordText {
    pub media_id: String,
    pub start: f64,
    pub text: String,
}

/// Text written over one caption, in place of its words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptionText {
    /// The moment its first word starts.
    pub at: SourcePoint,
    /// The caption's word ids when the text was written.
    pub words: Vec<String>,
    pub text: String,
}

/// A caption boundary set by hand after one word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptionBreak {
    pub word: String,
    /// True: the words either side stay in one caption. False: a caption
    /// ends after the word.
    pub join: bool,
}

/// The current edit, rebuilt from the history (`edit.json` is a cache of it).
/// It's a transcript-anchored timeline: an ordered list of clips minus the
/// removed spans.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Edit {
    /// Applied proposal ids, in the order they were first applied (a change
    /// undone and applied again keeps its place).
    pub applied: Vec<String>,
    pub clips: Vec<ClipUse>,
    pub removed: Vec<Removal>,
    pub captions: CaptionSettings,
    /// Tracks, top to bottom. Left out of `edit.json` while they're the defaults.
    #[serde(
        default = "default_tracks",
        deserialize_with = "tracks_read",
        skip_serializing_if = "is_default_tracks"
    )]
    pub tracks: Vec<Track>,
    /// Everything placed on tracks other than the main video.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<Placed>,
    /// Moments where the main video is split into separate pieces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<SourcePoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<SpeedRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sides_off: Vec<SideOff>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_texts: Vec<CaptionText>,
    /// Words marked for emphasis in captions, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emphasis: Vec<String>,
    /// Words marked off by hand, which the "keywords" style never marks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emphasis_off: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption_breaks: Vec<CaptionBreak>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub word_texts: Vec<WordText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inserts: Vec<Insert>,
    /// J and L cuts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_joins: Vec<AudioJoin>,
    #[serde(default, skip_serializing_if = "is_default_audio")]
    pub audio: AudioSettings,
    /// How stretches of the main video look and sound: transform, volume,
    /// playback.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<PieceLook>,
    /// Transform keyframes of the main video.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframe>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub freezes: Vec<Freeze>,
    /// The graphics style ("editorial" while unset; graphics.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics_style: Option<String>,
    /// What the "video" graphics style's look is made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics_look: Option<crate::graphics::LookParts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics_ground: Option<denkocut_motion::Ground>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voice: Vec<VoiceClean>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clip_sound: Vec<ClipSound>,
}

fn is_default_audio(a: &AudioSettings) -> bool {
    a == &AudioSettings::default()
}

impl Default for Edit {
    fn default() -> Self {
        Self {
            applied: Vec::new(),
            clips: Vec::new(),
            removed: Vec::new(),
            captions: CaptionSettings::default(),
            tracks: default_tracks(),
            placed: Vec::new(),
            splits: Vec::new(),
            speeds: Vec::new(),
            sides_off: Vec::new(),
            transitions: Vec::new(),
            markers: Vec::new(),
            caption_texts: Vec::new(),
            emphasis: Vec::new(),
            emphasis_off: Vec::new(),
            caption_breaks: Vec::new(),
            word_texts: Vec::new(),
            inserts: Vec::new(),
            audio_joins: Vec::new(),
            audio: AudioSettings::default(),
            attrs: Vec::new(),
            keyframes: Vec::new(),
            freezes: Vec::new(),
            graphics_style: None,
            graphics_look: None,
            graphics_ground: None,
            voice: Vec::new(),
            clip_sound: Vec::new(),
        }
    }
}

fn is_default_tracks(tracks: &[Track]) -> bool {
    tracks == default_tracks().as_slice()
}

/// Tracks as an older `edit.json` may have them: without the Captions track
/// older versions had.
fn tracks_read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Track>, D::Error> {
    let mut tracks = Vec::<Track>::deserialize(d)?;
    tracks.retain(|t| t.kind != TrackKind::Captions);
    Ok(tracks)
}

/// A kept span of source footage and where it lands in the output.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimelineSegment {
    pub media_id: String,
    pub src_start: f64,
    pub src_end: f64,
    pub out_start: f64,
    pub out_end: f64,
    /// Playback speed (1 is normal): `src` seconds take `src / speed` in the output.
    pub speed: f64,
    /// A freeze frame: the frame at `src_start` (= `src_end`) held from
    /// `out_start` to `out_end`.
    #[serde(skip_serializing_if = "is_false")]
    pub freeze: bool,
}

impl TimelineSegment {
    pub fn out_at(&self, src: f64) -> f64 {
        if self.freeze {
            return self.out_start;
        }
        self.out_start + (src - self.src_start) / self.speed
    }

    pub fn src_at(&self, out: f64) -> f64 {
        if self.freeze {
            return self.src_start;
        }
        self.src_start + (out - self.out_start) * self.speed
    }

    pub fn out_len(&self) -> f64 {
        self.out_end - self.out_start
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target {
    /// "16x9" or "9x16".
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// "fit" (letterbox, keep the whole picture) or "fill" (crop to fill).
    pub fit: String,
}

pub fn default_targets() -> Vec<Target> {
    vec![
        Target {
            name: "16x9".into(),
            width: 1920,
            height: 1080,
            fit: "fit".into(),
        },
        Target {
            name: "9x16".into(),
            width: 1080,
            height: 1920,
            fit: "fill".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_number_never_panics_on_an_odd_id() {
        assert_eq!(Track::new("v12").number(), 12);
        for odd in ["", "v", "é2", "vx"] {
            assert_eq!(Track::new(odd).number(), 0, "{odd}");
        }
    }

    #[test]
    fn author_parsing() {
        assert_eq!(Author::parse("human").kind, AuthorKind::Human);
        assert_eq!(Author::parse("agent:claude-code").name, "claude-code");
        assert_eq!(Author::parse("anything").kind, AuthorKind::Agent);
    }

    #[test]
    fn events_round_trip_as_tagged_json() {
        let ev = Event::Propose {
            id: "p1".into(),
            time: "2026-11-15T00:00:00Z".into(),
            author: Author::human(),
            reason: "tighten".into(),
            operation: Box::new(Operation::RemoveRanges {
                ranges: vec![TimeRange {
                    media_id: "m1".into(),
                    start: 1.0,
                    end: 2.0,
                }],
                label: "pause".into(),
            }),
        };
        let text = serde_json::to_string(&ev).unwrap();
        assert!(text.contains("\"event\":\"propose\""));
        assert!(text.contains("\"type\":\"remove_ranges\""));
        let back: Event = serde_json::from_str(&text).unwrap();
        assert_eq!(back.id(), "p1");
    }
}
