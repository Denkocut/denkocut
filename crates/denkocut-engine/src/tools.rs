// SPDX-License-Identifier: AGPL-3.0-only
//! Search order for each program:
//! 1. its `DENKOCUT_*` environment variable
//! 2. next to the running executable (how release builds bundle them), and
//!    in a macOS app's `Contents/Resources`
//! 3. a `tools/` (or `models/`) folder beside the executable, or in the
//!    source checkout it was built in (the dev layout)
//! 4. for yt-dlp and Deno, where `reference --action setup` downloads them
//!    (`link_tools::tools_dir`)
//! 5. the system `PATH`
//!
//! Speech models are also looked for where DenkoCut downloads them
//! (`speech_models::downloads_dir`).

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use crate::error::{Error, Result};
use crate::link_tools;
use crate::speech_models::{downloads_dir, SpeechModel, PARAKEET_V2, PARAKEET_V3, SPEECH_CHECK};
use crate::util::command;

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// Any of them may be missing; commands that need a missing program fail
/// with a clear hint.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Tools {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub whisper: Option<PathBuf>,
    pub whisper_model: Option<PathBuf>,
    /// whisper.cpp's `whisper-vad-speech-segments`, which says where a clip's
    /// sound is speech (transcribe's `--speech-only`).
    pub vad: Option<PathBuf>,
    pub vad_model: Option<PathBuf>,
    /// sherpa-onnx's `sherpa-onnx-offline`, which runs Parakeet.
    pub sherpa: Option<PathBuf>,
    pub parakeet_v2: Option<PathBuf>,
    pub parakeet_v3: Option<PathBuf>,
    pub face_model: Option<PathBuf>,
    /// For graphics behind the speaker (cutout.rs).
    pub cutout_model: Option<PathBuf>,
    /// The folder of the footage-search model (CLIP; find.rs).
    pub find_model: Option<PathBuf>,
    pub ytdlp: Option<PathBuf>,
    /// Runs YouTube's player script for yt-dlp, locked down.
    pub deno: Option<PathBuf>,
}

const CLIP_DIR: &str = "clip-vit-b32";

const FACE_MODEL: &str = "face_detection_yunet_2023mar.onnx";

const CUTOUT_MODEL: [&str; 2] = ["selfie-segmentation", "model.onnx"];

impl Tools {
    /// Never fails; missing programs are `None`.
    pub fn locate() -> Self {
        Self {
            ffmpeg: find_program(
                "DENKOCUT_FFMPEG",
                "ffmpeg",
                &["tools/ffmpeg/bin", "tools/ffmpeg", "tools"],
            ),
            ffprobe: find_program(
                "DENKOCUT_FFPROBE",
                "ffprobe",
                &["tools/ffmpeg/bin", "tools/ffmpeg", "tools"],
            ),
            whisper: find_program(
                "DENKOCUT_WHISPER",
                "whisper-cli",
                &[
                    "tools/whisper/Release",
                    "tools/whisper/bin",
                    "tools/whisper",
                    "tools",
                ],
            ),
            whisper_model: find_model(),
            vad: find_program(
                "DENKOCUT_VAD",
                "whisper-vad-speech-segments",
                &[
                    "tools/whisper/Release",
                    "tools/whisper/bin",
                    "tools/whisper",
                    "tools",
                ],
            ),
            vad_model: find_vad_model(),
            sherpa: find_program(
                "DENKOCUT_SHERPA",
                "sherpa-onnx-offline",
                &["tools/sherpa-onnx/bin", "tools/sherpa-onnx", "tools"],
            ),
            parakeet_v2: find_parakeet_model(&PARAKEET_V2),
            parakeet_v3: find_parakeet_model(&PARAKEET_V3),
            face_model: find_face_model(),
            cutout_model: find_cutout_model(),
            find_model: find_clip_model(),
            ytdlp: find_link_tool(&link_tools::YT_DLP, "DENKOCUT_YTDLP"),
            deno: find_link_tool(&link_tools::DENO, "DENKOCUT_DENO"),
        }
    }

    pub fn ffmpeg(&self) -> Result<&Path> {
        self.ffmpeg.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "FFmpeg".into(),
            hint:
                "Install FFmpeg and put it on PATH, or set DENKOCUT_FFMPEG to ffmpeg's full path."
                    .into(),
        })
    }

    pub fn ffprobe(&self) -> Result<&Path> {
        self.ffprobe.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "ffprobe".into(),
            hint: "ffprobe ships with FFmpeg. Put it on PATH, or set DENKOCUT_FFPROBE.".into(),
        })
    }

    pub fn whisper(&self) -> Result<(&Path, &Path)> {
        let program = self.whisper.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "whisper.cpp (whisper-cli)".into(),
            hint: "Put whisper-cli in tools/whisper/, on PATH, or set DENKOCUT_WHISPER.".into(),
        })?;
        let model = self.whisper_model.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "a whisper model".into(),
            hint: "Download Whisper in the Transcript panel's engine menu (or run `denkocut transcription --download whisper`), or set DENKOCUT_WHISPER_MODEL to a whisper.cpp model file.".into(),
        })?;
        Ok((program, model))
    }

    /// Optional: without it, every clip is transcribed.
    pub fn speech_check(&self) -> Option<(&Path, &Path)> {
        self.vad.as_deref().zip(self.vad_model.as_deref())
    }

    pub fn parakeet(&self, v3: bool) -> Result<(&Path, &Path)> {
        let program = self.sherpa.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "sherpa-onnx (sherpa-onnx-offline)".into(),
            hint: "Put sherpa-onnx-offline and its libraries in tools/sherpa-onnx/, on PATH, or set DENKOCUT_SHERPA.".into(),
        })?;
        let (model, id) = if v3 {
            (&self.parakeet_v3, "parakeet-v3")
        } else {
            (&self.parakeet_v2, "parakeet-v2")
        };
        let model = model.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: format!("the Parakeet {} model", &id[9..]),
            hint: format!("Download it in the Transcript panel's engine menu (or run `denkocut transcription --download {id}`), or set DENKOCUT_PARAKEET_MODEL to its folder."),
        })?;
        Ok((program, model))
    }

    pub fn face_model(&self) -> Result<&Path> {
        self.face_model
            .as_deref()
            .ok_or_else(|| Error::ToolMissing {
                tool: "the face model".into(),
                hint: format!(
                    "Put {FACE_MODEL} (OpenCV Zoo's YuNet) in models/, or set DENKOCUT_FACE_MODEL."
                ),
            })
    }

    pub fn cutout_model(&self) -> Result<&Path> {
        self.cutout_model
            .as_deref()
            .ok_or_else(|| Error::ToolMissing {
                tool: "the person cut-out model".into(),
                hint: format!(
                    "Put MediaPipe's selfie segmentation (onnx-community/mediapipe_selfie_segmentation, model.onnx) in models/{}/, or set DENKOCUT_CUTOUT_MODEL.",
                    CUTOUT_MODEL[0]
                ),
            })
    }

    pub fn find_model(&self) -> Result<&Path> {
        self.find_model.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "the footage-search model".into(),
            hint: format!("Put CLIP ViT-B/32 ({} and {}, with vocab.json and merges.txt) in models/{CLIP_DIR}/, or set DENKOCUT_FIND_MODEL to its folder.", crate::find::VISION, crate::find::TEXT),
        })
    }

    pub fn ytdlp(&self) -> Result<&Path> {
        self.ytdlp.as_deref().ok_or_else(|| Error::ToolMissing {
            tool: "yt-dlp".into(),
            hint: "Downloading YouTube links needs yt-dlp: run `denkocut reference --action setup` to download it (and Deno), or set DENKOCUT_YTDLP. A video file on this computer works without it.".into(),
        })
    }

    pub fn report(&self) -> Value {
        let entry = |path: &Option<PathBuf>, version_arg: Option<&str>| -> Value {
            match path {
                Some(p) => json!({
                    "found": true,
                    "path": p.display().to_string(),
                    "version": version_arg.and_then(|arg| version_line(p, arg)),
                }),
                None => json!({ "found": false }),
            }
        };
        let ready_to_edit = self.ffmpeg.is_some() && self.ffprobe.is_some();
        let ready_to_transcribe = self.whisper.is_some() && self.whisper_model.is_some()
            || self.sherpa.is_some() && (self.parakeet_v2.is_some() || self.parakeet_v3.is_some());
        let ready_to_find_faces = self.ffmpeg.is_some() && self.face_model.is_some();
        let ready_to_search_footage = self.ffmpeg.is_some() && self.find_model.is_some();
        let mut hints = Vec::new();
        if !ready_to_edit {
            hints.push("Install FFmpeg (it includes ffprobe) and make sure it is on PATH.");
        }
        if !ready_to_transcribe {
            hints.push("Transcribing on this computer needs whisper-cli and a model (run `denkocut transcription --download whisper`), or sherpa-onnx and a Parakeet model (`--download parakeet-v2` or `parakeet-v3`).");
        }
        if self.find_model.is_none() {
            hints.push(
                "Searching footage by what's in it needs CLIP ViT-B/32 in models/clip-vit-b32/.",
            );
        }
        if self.face_model.is_none() {
            hints.push("Finding faces needs models/face_detection_yunet_2023mar.onnx.");
        }
        if self.cutout_model.is_none() {
            hints.push("Graphics behind the speaker need models/selfie-segmentation/model.onnx.");
        }
        if self.ytdlp.is_none() || self.deno.is_none() {
            hints.push(
                "Downloading YouTube links needs yt-dlp, and Deno to keep working as YouTube changes: run `denkocut reference --action setup`.",
            );
        }
        json!({
            "ffmpeg": entry(&self.ffmpeg, Some("-version")),
            "ffprobe": entry(&self.ffprobe, Some("-version")),
            "whisper": entry(&self.whisper, None),
            "whisper_model": entry(&self.whisper_model, None),
            "speech_check": entry(&self.vad, None),
            "speech_check_model": entry(&self.vad_model, None),
            "sherpa": entry(&self.sherpa, None),
            "parakeet_v2": entry(&self.parakeet_v2, None),
            "parakeet_v3": entry(&self.parakeet_v3, None),
            "face_model": entry(&self.face_model, None),
            "cutout_model": entry(&self.cutout_model, None),
            "find_model": entry(&self.find_model, None),
            "yt_dlp": entry(&self.ytdlp, Some("--version")),
            "deno": entry(&self.deno, Some("--version")),
            "ready_to_edit": ready_to_edit,
            "ready_to_transcribe": ready_to_transcribe,
            "ready_to_find_faces": ready_to_find_faces,
            "ready_to_search_footage": ready_to_search_footage,
            "ready_to_fetch_links": self.ytdlp.is_some() && self.ffmpeg.is_some(),
            "hints": hints,
        })
    }
}

pub(crate) fn version_line(program: &Path, arg: &str) -> Option<String> {
    let out = command(program).arg(arg).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().next().map(|l| l.trim().to_string())
}

/// Never the current folder or the folders above it: an agent works inside
/// a project folder, which someone else may have written, and a `tools/`
/// planted there (or in a drive's root) would run as the person.
pub(crate) fn search_roots() -> Vec<PathBuf> {
    let Some(exe) = std::env::current_exe().ok() else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe.parent() {
        // A macOS app keeps its bundled files in Contents/Resources, beside the
        // Contents/MacOS folder its program is in: look there first.
        if let Some(contents) = dir.parent().filter(|_| dir.ends_with("Contents/MacOS")) {
            roots.push(contents.join("Resources"));
        }
        roots.push(dir.to_path_buf());
    }
    roots.extend(checkout_root(&exe));
    roots
}

/// The source checkout a program was built in (`<checkout>/target/...`), the
/// dev layout's `tools/` and `models/`.
fn checkout_root(exe: &Path) -> Option<PathBuf> {
    let target = exe
        .ancestors()
        .find(|d| d.file_name().is_some_and(|n| n == "target"))?;
    let root = target.parent()?;
    root.join("Cargo.toml")
        .is_file()
        .then(|| root.to_path_buf())
}

/// Where `setup` downloads it comes before `PATH`, so the latest copy wins
/// over an older one installed there.
fn find_link_tool(tool: &link_tools::LinkTool, env_var: &str) -> Option<PathBuf> {
    let sub = format!("tools/{}", tool.program);
    let downloaded = link_tools::tools_dir()
        .ok()
        .map(|t| tool.path_in(&t))
        .filter(|p| p.is_file());
    find_program_or(env_var, tool.program, &[&sub, "tools"], downloaded)
}

fn find_program(env_var: &str, name: &str, subdirs: &[&str]) -> Option<PathBuf> {
    find_program_or(env_var, name, subdirs, None)
}

/// `downloaded` is tried after the dev layout and before `PATH`.
fn find_program_or(
    env_var: &str,
    name: &str,
    subdirs: &[&str],
    downloaded: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Ok(value) = std::env::var(env_var) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    let file = format!("{name}{EXE}");
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(&file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for root in search_roots() {
        for sub in subdirs {
            let candidate = root.join(sub).join(&file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if downloaded.is_some() {
        return downloaded;
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(&file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_model() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("DENKOCUT_WHISPER_MODEL") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    // Preferred order: the most accurate that's still fast first.
    const PREFERRED: [&str; 8] = [
        "ggml-large-v3-turbo-q5_0.bin",
        "ggml-large-v3-turbo-q8_0.bin",
        "ggml-large-v3-turbo.bin",
        "ggml-small.bin",
        "ggml-base.bin",
        "ggml-medium.bin",
        "ggml-small.en.bin",
        "ggml-base.en.bin",
    ];
    for dir in model_dirs() {
        for name in PREFERRED {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_vad_model() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("DENKOCUT_VAD_MODEL") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    model_dirs()
        .into_iter()
        .map(|d| SPEECH_CHECK.path_in(&d))
        .find(|p| p.is_file())
}

pub(crate) const PARAKEET_FILES: [&str; 4] = [
    "encoder.int8.onnx",
    "decoder.int8.onnx",
    "joiner.int8.onnx",
    "tokens.txt",
];

fn model_dirs() -> Vec<PathBuf> {
    downloads_dir()
        .into_iter()
        .chain(search_roots().into_iter().map(|r| r.join("models")))
        .collect()
}

/// `DENKOCUT_PARAKEET_MODEL` counts only when its name says that version (a
/// folder whose name has "-v2" is v2, any other v3).
fn find_parakeet_model(model: &SpeechModel) -> Option<PathBuf> {
    let has_model = |d: &Path| PARAKEET_FILES.iter().all(|f| d.join(f).is_file());
    let folder = model.folder?;
    if let Ok(value) = std::env::var("DENKOCUT_PARAKEET_MODEL") {
        let path = PathBuf::from(value);
        let v2 = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains("-v2"));
        if has_model(&path) && v2 == folder.contains("-v2") {
            return Some(path);
        }
    }
    model_dirs()
        .into_iter()
        .map(|d| d.join(folder))
        .find(|d| has_model(d))
}

fn find_face_model() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("DENKOCUT_FACE_MODEL") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join(FACE_MODEL)));
    beside_exe
        .into_iter()
        .chain(
            search_roots()
                .into_iter()
                .map(|r| r.join("models").join(FACE_MODEL)),
        )
        .find(|p| p.is_file())
}

fn find_cutout_model() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("DENKOCUT_CUTOUT_MODEL") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    search_roots()
        .into_iter()
        .map(|r| r.join("models").join(CUTOUT_MODEL[0]).join(CUTOUT_MODEL[1]))
        .find(|p| p.is_file())
}

fn find_clip_model() -> Option<PathBuf> {
    let has_model =
        |d: &Path| d.join(crate::find::VISION).is_file() && d.join(crate::find::TEXT).is_file();
    if let Ok(value) = std::env::var("DENKOCUT_FIND_MODEL") {
        let path = PathBuf::from(value);
        if has_model(&path) {
            return Some(path);
        }
    }
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join(CLIP_DIR)));
    beside_exe
        .into_iter()
        .chain(
            search_roots()
                .into_iter()
                .map(|r| r.join("models").join(CLIP_DIR)),
        )
        .find(|d| has_model(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_folder_is_never_searched_for_programs() {
        let cwd = std::env::current_dir().unwrap();
        let roots = search_roots();
        assert!(!roots.contains(&cwd), "{roots:?}");
        let drive_root = cwd.ancestors().last().unwrap().to_path_buf();
        assert!(!roots.contains(&drive_root), "{roots:?}");
    }

    #[test]
    fn the_dev_layout_is_the_checkout_a_program_was_built_in() {
        let base = std::env::temp_dir().join(format!("denkocut-tools-{}", std::process::id()));
        let checkout = base.join("checkout");
        std::fs::create_dir_all(checkout.join("target/debug/deps")).unwrap();
        std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
        let built = checkout.join("target/debug/deps/denkocut.exe");
        assert_eq!(checkout_root(&built), Some(checkout.clone()));
        assert_eq!(
            checkout_root(&base.join("Program Files/DenkoCut/denkocut.exe")),
            None
        );
        std::fs::remove_file(checkout.join("Cargo.toml")).unwrap();
        assert_eq!(checkout_root(&built), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
