// SPDX-License-Identifier: AGPL-3.0-only

mod mcp;

use std::process::ExitCode;
use std::sync::Arc;

use std::path::PathBuf;

use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser, Subcommand};
use denkocut_engine::agents;
use denkocut_engine::commands::{self, Command, Ctx};
use denkocut_engine::error::{self, Code};
use denkocut_engine::model::{Author, AuthorKind};
use serde_json::{json, Value};

fn guide() -> &'static str {
    denkocut_engine::guide::text()
}

const AUTHOR_BY_ENV_VAR: &[(&str, &str)] = &[("CLAUDECODE", "agent:claude-code")];

fn resolve_author(flag: Option<&str>, var: impl Fn(&str) -> Option<String>) -> String {
    match flag {
        Some(author) => author.to_string(),
        None => AUTHOR_BY_ENV_VAR
            .iter()
            .find(|(name, _)| var(name).is_some_and(|value| !value.is_empty()))
            .map_or("agent:cli", |(_, author)| author)
            .to_string(),
    }
}

#[derive(Parser)]
#[command(
    name = "denkocut",
    version,
    about = "DenkoCut: edit video by saying what you want. Every change is a reviewable proposal.",
    after_help = "Typical flow: init <folder> → analyze → transcript → cut/restore/clip/captions → apply → render → export.\nAgents: run `denkocut --help` for the full guide, and add `--json` to commands. MCP clients: run `denkocut mcp`.",
    after_long_help = guide()
)]
struct Cli {
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,

    /// Who is acting: "human", "agent" or "agent:<name>". Recorded in the history.
    /// Defaults to agent:claude-code inside Claude Code and agent:cli otherwise.
    #[arg(long = "as", global = true)]
    author: Option<String>,

    /// Apply changes as they're made, without --apply: "small" (only pause
    /// and filler-word cuts) or "all". The desktop app sets it for its agents.
    #[arg(long, global = true, value_enum)]
    auto_apply: Option<commands::AutoApply>,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check that FFmpeg, whisper and a speech model are available.
    Doctor(commands::Doctor),
    /// Create (or update) a project for a folder of clips; --new starts an empty one.
    Init(commands::Init),
    /// Add media files or folders from anywhere (referenced, never copied).
    Add(commands::Add),
    /// Save a copy of the project in a new folder (the footage stays where it is).
    Copy(commands::CopyProject),
    /// Project overview: clips, edit length, pending proposals.
    Status(commands::Status),
    /// Show a media file's format and any problems.
    Probe(commands::Probe),
    /// Transcribe clips locally with word timings.
    Transcribe(commands::Transcribe),
    /// Show the transcript with word ids, marking removed words.
    Transcript(commands::TranscriptView),
    /// Transcribe everything and propose a clean-up, in one step.
    Analyze(commands::Analyze),
    /// Propose removing pauses, filler words, retakes and silent clips.
    Clean(commands::Clean),
    /// Propose removing words or a time range.
    Cut(commands::Cut),
    /// Propose bringing back removed footage.
    Restore(commands::Restore),
    /// Propose including, leaving out or trimming a clip.
    Clip(commands::Clip),
    /// Propose caption settings.
    Captions(commands::Captions),
    /// Write other text on one caption, or bring back the transcript's words.
    CaptionText(commands::CaptionTextCmd),
    /// Mark words for emphasis in captions, or take the marks away.
    Emphasis(commands::EmphasisCmd),
    /// End a caption after a word, join two captions, or clear either.
    CaptionBreak(commands::CaptionBreakCmd),
    /// Spell one word of a transcript another way, or as it was heard again.
    WordText(commands::WordText),
    /// List proposals.
    Proposals(commands::Proposals),
    /// Apply proposals.
    Apply(commands::Apply),
    /// Reject proposals.
    Reject(commands::Reject),
    /// Undo applied proposals (the most recent one if no ids are given).
    Undo(commands::Undo),
    /// Apply again the change most recently undone.
    Redo(commands::Redo),
    /// Put a video, still or sound on a timeline track, or move one already placed.
    Place(commands::Place),
    /// Take something placed off its track.
    Unplace(commands::Unplace),
    /// Add, remove, hide, mute or lock a timeline track.
    Track(commands::TrackCmd),
    /// Split the main video or a placed clip at a moment.
    Split(commands::Split),
    /// Trim the start or end of a clip.
    Trim(commands::Trim),
    /// Show an earlier or later part of a clip's footage in the same place.
    Slip(commands::Slip),
    /// Change how fast a clip plays.
    Speed(commands::Speed),
    /// Move, size, turn, fade, crop or blend a picture, with keyframes.
    Transform(commands::TransformCmd),
    /// The person's own skills: list, show, save or remove them.
    Skill(commands::SkillCmd),
    /// Picture-in-picture, a split screen or a grid with placed pictures.
    Layout(commands::LayoutCmd),
    /// Clean up a clip's sound: take noise out, or isolate the voice.
    Voice(commands::VoiceCmd),
    /// Measure clips' sound: the voice, the room, peaks and channels.
    Sound(commands::SoundCmd),
    /// Find footage by what's in it, in the project's videos and stills.
    Find(commands::FindCmd),
    /// Find where faces are in videos, on this computer.
    Faces(commands::FacesCmd),
    /// Punch in or zoom slowly on the main video, or punch in at every jump cut.
    Zoom(commands::ZoomCmd),
    /// Change the volume of a piece or a placed sound.
    Gain(commands::Gain),
    /// Hold a frame of the main video for a few seconds.
    Freeze(commands::FreezeCmd),
    /// Add or remove a transition on a cut of the main video.
    Transition(commands::TransitionCmd),
    /// Add or remove a marker.
    Marker(commands::MarkerCmd),
    /// Silence the sound or blank the picture of part of the main video.
    Side(commands::SideCmd),
    /// Close the gaps between the items on a track.
    CloseGaps(commands::CloseGaps),
    /// Make the sound at a cut straight, a J cut or an L cut.
    AudioCut(commands::AudioCut),
    /// Crossfade the main video's sound at every cut.
    Audio(commands::AudioCmd),
    /// Delete a piece, a range or a placed item, leaving a gap or closing it up.
    Delete(commands::Delete),
    /// Swap a stretch of the main video for other footage.
    Replace(commands::Replace),
    /// Splice footage into the main video at a moment.
    Insert(commands::InsertCmd),
    /// List, make, switch and rename versions of the edit.
    Version(commands::VersionCmd),
    /// Let several computers add to a project (sync), and show this computer's tag.
    Sync(commands::SyncCmd),
    /// List, add, remove, pause, resume or change the agents on this video, each in its own area.
    Agent(commands::AgentCmd),
    /// What happened since a revision: proposals, decisions and versions, oldest first.
    Activity(commands::ActivityCmd),
    /// List, read, add to, rename or delete your saved conversations with an agent.
    Conversation(commands::ConversationCmd),
    /// Make small preview copies of the videos for live playback.
    Proxy(commands::ProxyCmd),
    /// A small picture of a video or still, for a thumbnail.
    Poster(commands::PosterCmd),
    /// A song's tempo, beats, bars, loudness, sections and where it takes off.
    Music(commands::MusicCmd),
    /// Look at a frame's waveform, parade and vectorscope, with the numbers behind them.
    /// Colour-grade a piece, a clip or a placed picture.
    Grade(Box<commands::GradeCmd>),
    /// Write a grade as a .cube LUT for the live preview.
    Lut(commands::LutCmd),
    Scopes(commands::ScopesCmd),
    Shots(commands::ShotsCmd),
    /// Ask the hosted critic to score the finished cut and say what to fix.
    Critique(commands::CritiqueCmd),
    /// Match takes to a reference take with a grade per take.
    Match(commands::MatchCmd),
    /// List, add, remove or suggest B-roll moments in the transcript.
    Moments(commands::MomentsCmd),
    /// Show or choose the project's graphics style.
    GraphicsStyle(commands::GraphicsStyleCmd),
    /// Show or change your brand kit on this computer (free).
    BrandKit(commands::BrandKitCmd),
    /// Show, save or clear your editing preferences: how you like videos edited (every project).
    EditingPreferences(commands::EditingPreferencesCmd),
    /// Show, add to or rewrite the video's notes: its brief and standing instructions every agent reads.
    Notes(commands::NotesCmd),
    /// Add, list or study reference videos (links or files) for your editing preferences.
    Reference(commands::ReferenceCmd),
    /// Show or choose how clips are transcribed, for every project.
    Transcription(commands::TranscriptionCmd),
    /// Put a graphic (stat, title, lower third, quote, key phrase, list or a mark on a picture) on a video track, or change one.
    Graphic(Box<commands::GraphicCmd>),
    /// Draw a graphic's frames now and check them (export draws them by itself).
    GraphicRender(commands::GraphicRenderCmd),
    /// Draw a graphic small, as PNG pictures, to look at it or play it.
    GraphicPreview(commands::GraphicPreviewCmd),
    /// Render a fast preview.
    Render(commands::Render),
    /// List the export presets and the encoders this computer has.
    Presets(commands::PresetsCmd),
    /// Export the final video (one target or several presets) and run quality checks.
    Export(commands::Export),
    /// Run quality checks on a video file.
    Check(commands::Check),
    /// Show the edit on the output timeline: segments, cuts, captions, audio levels.
    Timeline(commands::TimelineView),
    /// Serve every command to AI agents over MCP (stdio).
    Mcp {
        /// Offer only the commands an agent working on this area can use:
        /// every one but those whose changes all fall in other areas.
        #[arg(long, value_enum)]
        area: Option<denkocut_engine::agents::Area>,
    },
    /// Run any command with its input as JSON (for tools that already have JSON).
    #[command(hide = true)]
    Call {
        /// The command's name, e.g. place.
        name: String,
        /// Its input as a JSON object.
        #[arg(long, default_value = "{}")]
        input: String,
    },
}

fn run(cmd: Cmd, ctx: &Ctx) -> denkocut_engine::Result<Value> {
    match cmd {
        Cmd::Doctor(c) => c.run(ctx),
        Cmd::Init(c) => c.run(ctx),
        Cmd::Add(c) => c.run(ctx),
        Cmd::Copy(c) => c.run(ctx),
        Cmd::Status(c) => c.run(ctx),
        Cmd::Probe(c) => c.run(ctx),
        Cmd::Transcribe(c) => c.run(ctx),
        Cmd::Transcript(c) => c.run(ctx),
        Cmd::Analyze(c) => c.run(ctx),
        Cmd::Clean(c) => c.run(ctx),
        Cmd::Cut(c) => c.run(ctx),
        Cmd::Restore(c) => c.run(ctx),
        Cmd::Clip(c) => c.run(ctx),
        Cmd::Captions(c) => c.run(ctx),
        Cmd::CaptionText(c) => c.run(ctx),
        Cmd::Emphasis(c) => c.run(ctx),
        Cmd::CaptionBreak(c) => c.run(ctx),
        Cmd::WordText(c) => c.run(ctx),
        Cmd::Proposals(c) => c.run(ctx),
        Cmd::Apply(c) => c.run(ctx),
        Cmd::Reject(c) => c.run(ctx),
        Cmd::Undo(c) => c.run(ctx),
        Cmd::Redo(c) => c.run(ctx),
        Cmd::Place(c) => c.run(ctx),
        Cmd::Unplace(c) => c.run(ctx),
        Cmd::Track(c) => c.run(ctx),
        Cmd::Split(c) => c.run(ctx),
        Cmd::Trim(c) => c.run(ctx),
        Cmd::Slip(c) => c.run(ctx),
        Cmd::Speed(c) => c.run(ctx),
        Cmd::Transform(c) => c.run(ctx),
        Cmd::Zoom(c) => c.run(ctx),
        Cmd::Faces(c) => c.run(ctx),
        Cmd::Find(c) => c.run(ctx),
        Cmd::Voice(c) => c.run(ctx),
        Cmd::Sound(c) => c.run(ctx),
        Cmd::Layout(c) => c.run(ctx),
        Cmd::Skill(c) => c.run(ctx),
        Cmd::Gain(c) => c.run(ctx),
        Cmd::Freeze(c) => c.run(ctx),
        Cmd::Transition(c) => c.run(ctx),
        Cmd::Marker(c) => c.run(ctx),
        Cmd::Side(c) => c.run(ctx),
        Cmd::CloseGaps(c) => c.run(ctx),
        Cmd::AudioCut(c) => c.run(ctx),
        Cmd::Audio(c) => c.run(ctx),
        Cmd::Delete(c) => c.run(ctx),
        Cmd::Replace(c) => c.run(ctx),
        Cmd::Insert(c) => c.run(ctx),
        Cmd::Version(c) => c.run(ctx),
        Cmd::Sync(c) => c.run(ctx),
        Cmd::Agent(c) => c.run(ctx),
        Cmd::Activity(c) => c.run(ctx),
        Cmd::Conversation(c) => c.run(ctx),
        Cmd::Proxy(c) => c.run(ctx),
        Cmd::Poster(c) => c.run(ctx),
        Cmd::Music(c) => c.run(ctx),
        Cmd::Grade(c) => (*c).run(ctx),
        Cmd::Lut(c) => c.run(ctx),
        Cmd::Scopes(c) => c.run(ctx),
        Cmd::Shots(c) => c.run(ctx),
        Cmd::Critique(c) => c.run(ctx),
        Cmd::Match(c) => c.run(ctx),
        Cmd::Moments(c) => c.run(ctx),
        Cmd::GraphicsStyle(c) => c.run(ctx),
        Cmd::BrandKit(c) => c.run(ctx),
        Cmd::EditingPreferences(c) => c.run(ctx),
        Cmd::Notes(c) => c.run(ctx),
        Cmd::Reference(c) => c.run(ctx),
        Cmd::Transcription(c) => c.run(ctx),
        Cmd::Graphic(c) => (*c).run(ctx),
        Cmd::GraphicRender(c) => c.run(ctx),
        Cmd::GraphicPreview(c) => c.run(ctx),
        Cmd::Render(c) => c.run(ctx),
        Cmd::Presets(c) => c.run(ctx),
        Cmd::Export(c) => c.run(ctx),
        Cmd::Check(c) => c.run(ctx),
        Cmd::Timeline(c) => c.run(ctx),
        Cmd::Mcp { .. } => unreachable!("handled in main"),
        Cmd::Call { name, input } => {
            let args: Value = serde_json::from_str(&input)
                .map_err(|e| error::invalid(format!("--input isn't valid JSON: {e}")))?;
            commands::run_json(&name, args, ctx)
        }
    }
}

/// Turns a panic (a bug) into an error, so the caller still gets an answer
/// and the MCP server keeps serving.
fn guarded(f: impl FnOnce() -> denkocut_engine::Result<Value>) -> denkocut_engine::Result<Value> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(error::failed(
            "the command stopped unexpectedly (a bug in DenkoCut). Check `status` before trying again, and please report it.",
        ))
    })
}

fn print_human(value: &Value) {
    match value.get("text").and_then(Value::as_str) {
        Some(text) => print!("{text}"),
        None => println!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_default()
        ),
    }
}

const EXIT_CHECKS_FAILED: u8 = 3;

fn checks_failed(value: &Value) -> bool {
    value.pointer("/checks/passed") == Some(&Value::Bool(false))
        || value.get("passed") == Some(&Value::Bool(false))
}

/// Every command's folder is its `project` argument.
fn project_of(matches: &ArgMatches) -> Option<(PathBuf, bool)> {
    let (_, sub) = matches.subcommand()?;
    let project = sub.try_get_one::<PathBuf>("project").ok()??.clone();
    let dry_run = sub
        .try_get_one::<bool>("dry_run")
        .ok()
        .flatten()
        .copied()
        .unwrap_or(false);
    Some((project, dry_run))
}

fn main() -> ExitCode {
    let parsed = Cli::command().try_get_matches().and_then(|matches| {
        Cli::from_arg_matches(&matches)
            .map(|cli| (cli, matches))
            .map_err(|e| e.format(&mut Cli::command()))
    });
    let (cli, matches) = match parsed {
        Ok(parsed) => parsed,
        Err(e) => {
            // With --json, bad arguments answer in JSON too (help and the
            // version aren't errors and print as usual).
            if e.use_stderr() && std::env::args().any(|a| a == "--json") {
                let text = e.render().to_string();
                println!(
                    "{}",
                    json!({ "ok": false, "error": text.trim(), "code": Code::InvalidInput })
                );
                return ExitCode::from(e.exit_code().clamp(0, 255) as u8);
            }
            e.exit()
        }
    };
    let gated = matches!(cli.command, Cmd::Export(_) | Cmd::Check(_));
    if let Cmd::Mcp { area } = cli.command {
        let author = cli.author.as_deref().map(Author::parse);
        return match mcp::serve(author, cli.auto_apply, area.unwrap_or_default()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("denkocut mcp: {e:#}");
                ExitCode::FAILURE
            }
        };
    }

    let quiet = cli.json;
    let progress: commands::Progress = Arc::new(move |m: &str| {
        if !quiet {
            eprintln!("{m}");
        } else {
            eprintln!("{}", json!({ "progress": m }));
        }
    });
    let author = resolve_author(cli.author.as_deref(), |k| std::env::var(k).ok());
    let mut ctx = Ctx::new(Author::parse(&author), progress);
    ctx.auto_apply = cli.auto_apply;
    // An agent the person listed shows as connected while it works here. A
    // dry run leaves no trace, and this never stops the command.
    if let Some((project, false)) = project_of(&matches) {
        if ctx.author.kind == AuthorKind::Agent {
            let _ = agents::record_seen(&project, &ctx.author, None);
        }
    }

    match guarded(|| run(cli.command, &ctx)) {
        Ok(value) => {
            if cli.json {
                println!("{}", json!({ "ok": true, "result": value }));
            } else {
                print_human(&value);
            }
            if gated && checks_failed(&value) {
                ExitCode::from(EXIT_CHECKS_FAILED)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            if cli.json {
                println!(
                    "{}",
                    json!({ "ok": false, "error": e.to_string(), "code": e.code() })
                );
            } else {
                eprintln!("error: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn as_flag_wins_over_the_environment() {
        let author = resolve_author(Some("agent:codex"), env(&[("CLAUDECODE", "1")]));
        assert_eq!(author, "agent:codex");
    }

    #[test]
    fn claude_code_is_detected_from_its_environment() {
        assert_eq!(
            resolve_author(None, env(&[("CLAUDECODE", "1")])),
            "agent:claude-code"
        );
    }

    #[test]
    fn empty_or_missing_variable_falls_back_to_cli() {
        assert_eq!(
            resolve_author(None, env(&[("CLAUDECODE", "")])),
            "agent:cli"
        );
        assert_eq!(resolve_author(None, env(&[])), "agent:cli");
    }

    #[test]
    fn every_engine_command_is_a_subcommand_with_the_same_name() {
        use clap::CommandFactory;
        let mut subcommands: Vec<String> = Cli::command()
            .get_subcommands()
            .map(|c| c.get_name().to_string())
            .filter(|n| !["mcp", "call", "help"].contains(&n.as_str()))
            .collect();
        let mut engine: Vec<String> = commands::list()
            .iter()
            .map(|c| c.name.to_string())
            .collect();
        subcommands.sort();
        engine.sort();
        assert_eq!(subcommands, engine);
    }

    /// The guide's "Main inputs" column is what a command-line agent reads
    /// (tool agents get the schemas instead), so it names only real options.
    #[test]
    fn the_guides_inputs_column_names_only_real_options() {
        use clap::CommandFactory;
        let cli = Cli::command();
        let globals: Vec<String> = cli
            .get_arguments()
            .filter_map(|a| a.get_long().map(str::to_string))
            .collect();
        let guide = guide();
        let table = &guide[guide.find("## Commands").unwrap()..guide.find("## Over MCP").unwrap()];
        let mut unknown = Vec::new();
        for row in table.lines().filter(|l| l.starts_with("| `")) {
            let name = row[3..].split(['`', ' ']).next().unwrap();
            let cmd = cli
                .find_subcommand(name)
                .unwrap_or_else(|| panic!("{name} is no command"));
            let longs: Vec<&str> = cmd
                .get_arguments()
                .flat_map(|a| {
                    a.get_long()
                        .into_iter()
                        .chain(a.get_all_aliases().into_iter().flatten())
                })
                .collect();
            let inputs = row
                .trim_end()
                .trim_end_matches('|')
                .rsplit_once('|')
                .unwrap()
                .1;
            for flag in inputs.split("--").skip(1) {
                let flag: String = flag
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if !flag.is_empty() && !longs.contains(&flag.as_str()) && !globals.contains(&flag) {
                    unknown.push(format!("{name} --{flag}"));
                }
            }
        }
        assert!(
            unknown.is_empty(),
            "options the guide names that don't exist: {unknown:?}"
        );
    }

    #[test]
    fn a_panicking_command_becomes_an_error() {
        let result = guarded(|| panic!("boom"));
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("stopped unexpectedly"));
        assert_eq!(guarded(|| Ok(json!(1))).unwrap(), json!(1));
    }
}
