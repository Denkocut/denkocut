// SPDX-License-Identifier: AGPL-3.0-only
//! Every video and still is looked at once, on this computer, a frame every
//! `EVERY` seconds, and each frame is turned into a CLIP embedding (OpenAI's
//! CLIP ViT-B/32, MIT licence, an 8-bit ONNX build run with tract).
//!
//! What comes back are shots, not frames: the stretch between two changes of
//! picture around the best frame (shots.rs finds them), as seconds of the
//! clip's file, ready for `place --from --to` or `replace`.
//!
//! Embeddings are cached in `index/looks-<id>-<fingerprint>.json` as 8-bit
//! numbers; only those numbers are kept, never a picture.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;

use crate::error::{failed, invalid, tool_missing, Error, Result};
use crate::model::MediaKind;
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines, round3, write_json};

/// Changes when the looking changes, so old caches aren't reused.
const RECIPE: &str = "looks-1";
/// Seconds between the frames looked at.
pub const EVERY: f64 = 2.0;
/// CLIP looks at 224 x 224 pictures.
const SIDE: usize = 224;
const DIM: usize = 512;
/// CLIP's text: 77 tokens, starting and ending with these.
const CONTEXT: usize = 77;
const START: i64 = 49406;
const END: i64 = 49407;

pub const VISION: &str = "vision_model_quantized.onnx";
pub const TEXT: &str = "text_model_quantized.onnx";
const VOCAB: &str = "vocab.json";
const MERGES: &str = "merges.txt";

/// One frame's embedding, `t` seconds into the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub t: f64,
    /// The unit-length embedding times 127, rounded.
    pub v: Vec<i8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Looks {
    pub recipe: String,
    pub every: f64,
    pub frames: Vec<Frame>,
}

fn cache_path(project: &Project, media_id: &str) -> Result<PathBuf> {
    let item = project.media(media_id)?;
    let print: String = item
        .fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    Ok(project
        .dir
        .join("index")
        .join(format!("looks-{media_id}-{print}.json")))
}

pub fn cached(project: &Project, media_id: &str) -> Option<Looks> {
    let text = std::fs::read_to_string(cache_path(project, media_id).ok()?).ok()?;
    serde_json::from_str::<Looks>(&text)
        .ok()
        .filter(|l| l.recipe == RECIPE)
}

/// Whether a media item can be looked at: videos with a picture, and stills.
pub fn lookable(project: &Project, media_id: &str) -> bool {
    project.media(media_id).is_ok_and(|m| {
        (m.kind == MediaKind::Video && m.info.has_video) || m.kind == MediaKind::Image
    })
}

pub fn ensure(
    tools: &Tools,
    model: &mut Model,
    project: &Project,
    media_id: &str,
    progress: &dyn Fn(&str),
) -> Result<Looks> {
    if !lookable(project, media_id) {
        return Err(invalid(format!("{media_id} has no picture to look at")));
    }
    if let Some(found) = cached(project, media_id) {
        return Ok(found);
    }
    let item = project.media(media_id)?;
    progress(&format!("Looking through {} ...", item.path));
    let still = item.kind == MediaKind::Image;
    let mut frames = Vec::new();
    for_each_frame(tools, &project.media_path(item), still, |k, rgb| {
        let v = model.embed_picture(rgb)?;
        frames.push(Frame {
            t: round3(k as f64 * EVERY),
            v: v.iter()
                .map(|x| (x * 127.0).round().clamp(-127.0, 127.0) as i8)
                .collect(),
        });
        Ok(())
    })?;
    let looks = Looks {
        recipe: RECIPE.into(),
        every: EVERY,
        frames,
    };
    std::fs::create_dir_all(project.dir.join("index"))?;
    write_json(&cache_path(project, media_id)?, &looks)?;
    Ok(looks)
}

/// Read a frame every `EVERY` seconds (a still: its one picture) through
/// FFmpeg as CLIP takes it: the middle of the picture, 224 pixels square,
/// RGB.
fn for_each_frame(
    tools: &Tools,
    path: &Path,
    still: bool,
    mut each: impl FnMut(usize, &[u8]) -> Result<()>,
) -> Result<()> {
    let shape = format!(
        "scale={SIDE}:{SIDE}:force_original_aspect_ratio=increase:flags=bicubic,crop={SIDE}:{SIDE}"
    );
    let filter = if still {
        shape
    } else {
        format!("fps=1/{EVERY},{shape}")
    };
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-vf"])
        .arg(filter);
    if still {
        cmd.args(["-frames:v", "1"]);
    }
    let mut child = cmd
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let mut frame = vec![0u8; SIDE * SIDE * 3];
    if let Some(mut stdout) = child.stdout.take() {
        let mut k = 0;
        while stdout.read_exact(&mut frame).is_ok() {
            each(k, &frame)?;
            k += 1;
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (find)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(())
}

type Plan = std::sync::Arc<TypedRunnableModel>;

fn model_error(e: impl std::fmt::Display) -> Error {
    failed(format!("the footage model couldn't run: {e:#}"))
}

/// CLIP's two halves and its tokenizer, each loaded the first time it's
/// needed: a search of footage looked through before needs only the words'
/// half, which loads far faster than the pictures'.
pub struct Model {
    dir: PathBuf,
    vision: Option<Plan>,
    /// The words' half, how many inputs it takes (ids, maybe a mask), and
    /// the tokenizer.
    text: Option<(Plan, usize, Tokenizer)>,
}

/// The ONNX reader, told to work shapes out itself: the export's stored
/// shapes name the batch size symbolically, which conflicts with the batch
/// of one this runs.
fn onnx() -> tract_onnx::Onnx {
    tract_onnx::onnx()
        .with_ignore_value_info(true)
        .with_ignore_output_shapes(true)
}

/// The output that holds the embedding: the one labelled `*_embeds`.
fn embeds_output(model: &InferenceModel) -> Result<usize> {
    let outlets = model.output_outlets().map_err(model_error)?;
    outlets
        .iter()
        .position(|o| {
            model
                .outlet_label(*o)
                .is_some_and(|l| l.ends_with("embeds"))
        })
        .ok_or_else(|| failed("the footage model has no embedding output"))
}

impl Model {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            vision: None,
            text: None,
        }
    }

    fn vision(&mut self) -> Result<&Plan> {
        if self.vision.is_none() {
            let dir = &self.dir;
            let mut m = onnx()
                .model_for_path(dir.join(VISION))
                .map_err(model_error)?
                .with_input_fact(0, f32::fact([1, 3, SIDE, SIDE]).into())
                .map_err(model_error)?;
            let out = embeds_output(&m)?;
            let outlet = m.output_outlets().map_err(model_error)?[out];
            m.select_output_outlets(&[outlet]).map_err(model_error)?;
            self.vision = Some(
                m.into_optimized()
                    .map_err(model_error)?
                    .into_runnable()
                    .map_err(model_error)?,
            );
        }
        self.vision
            .as_ref()
            .ok_or_else(|| failed("the footage model didn't load"))
    }

    fn text(&mut self) -> Result<&(Plan, usize, Tokenizer)> {
        if self.text.is_none() {
            let dir = &self.dir;
            let mut m = onnx().model_for_path(dir.join(TEXT)).map_err(model_error)?;
            let inputs = m.input_outlets().map_err(model_error)?.len();
            for k in 0..inputs {
                m = m
                    .with_input_fact(k, i64::fact([1, CONTEXT]).into())
                    .map_err(model_error)?;
            }
            let out = embeds_output(&m)?;
            let outlet = m.output_outlets().map_err(model_error)?[out];
            m.select_output_outlets(&[outlet]).map_err(model_error)?;
            let plan = m
                .into_optimized()
                .map_err(model_error)?
                .into_runnable()
                .map_err(model_error)?;
            self.text = Some((plan, inputs, Tokenizer::load(dir)?));
        }
        self.text
            .as_ref()
            .ok_or_else(|| failed("the footage model didn't load"))
    }

    /// The unit-length embedding of a 224 x 224 RGB picture.
    pub fn embed_picture(&mut self, rgb: &[u8]) -> Result<Vec<f32>> {
        // CLIP's own normalization of each channel.
        const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
        const STD: [f32; 3] = [0.268_629_54, 0.261_302_6, 0.275_777_1];
        let plane = SIDE * SIDE;
        let mut input = vec![0f32; 3 * plane];
        for (i, px) in rgb.as_chunks::<3>().0.iter().enumerate() {
            for c in 0..3 {
                input[c * plane + i] = (px[c] as f32 / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let tensor = tract_ndarray::Array4::from_shape_vec((1, 3, SIDE, SIDE), input)
            .map_err(model_error)?
            .into_tensor();
        let out = self
            .vision()?
            .run(tvec!(tensor.into()))
            .map_err(model_error)?;
        unit(&out[0])
    }

    pub fn embed_text(&mut self, text: &str) -> Result<Vec<f32>> {
        let (plan, inputs_wanted, tokens) = self.text()?;
        let ids = tokens.encode(text);
        let used = ids
            .iter()
            .position(|&id| id == END)
            .map_or(ids.len(), |k| k + 1);
        let mask: Vec<i64> = (0..CONTEXT).map(|k| i64::from(k < used)).collect();
        let tensor = |v: Vec<i64>| -> Result<TValue> {
            Ok(tract_ndarray::Array2::from_shape_vec((1, CONTEXT), v)
                .map_err(model_error)?
                .into_tensor()
                .into())
        };
        let mut inputs = tvec!(tensor(ids)?);
        if *inputs_wanted > 1 {
            inputs.push(tensor(mask)?);
        }
        let out = plan.run(inputs).map_err(model_error)?;
        unit(&out[0])
    }
}

fn unit(t: &TValue) -> Result<Vec<f32>> {
    let v: Vec<f32> = t
        .to_plain_array_view::<f32>()
        .map_err(model_error)?
        .iter()
        .copied()
        .collect();
    if v.len() != DIM {
        return Err(failed(format!(
            "the footage model gave {} numbers, not {DIM}",
            v.len()
        )));
    }
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    Ok(v.iter().map(|x| x / len).collect())
}

/// CLIP's byte-pair tokenizer: lowercase words, split as CLIP splits them,
/// each word's bytes merged pair by pair in the order `merges.txt` ranks
/// them, the last piece of a word marked with `</w>`.
pub struct Tokenizer {
    vocab: HashMap<String, i64>,
    ranks: HashMap<(String, String), usize>,
    /// Each byte as the character that stands for it in the vocabulary.
    bytes: Vec<char>,
}

/// The characters that stand for bytes: printable ones stand for
/// themselves, the rest are moved past 255 in order (GPT-2's scheme, which
/// CLIP's vocabulary uses).
fn byte_chars() -> Vec<char> {
    let printable =
        |b: u32| (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
    let mut next = 256;
    (0u32..256)
        .map(|b| {
            if printable(b) {
                char::from_u32(b).unwrap_or(' ')
            } else {
                let c = char::from_u32(next).unwrap_or(' ');
                next += 1;
                c
            }
        })
        .collect()
}

/// Split text the way CLIP does: contractions ('s, 't, 're, 've, 'm, 'll,
/// 'd), runs of letters, single digits, and runs of anything else that
/// isn't a space.
fn words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let other = |c: char| !c.is_whitespace() && !c.is_alphabetic() && !c.is_numeric();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '\'' {
            let rest: String = chars[i + 1..].iter().take(2).collect();
            let found = ["ll", "re", "ve", "s", "t", "m", "d"]
                .into_iter()
                .find(|s| rest.starts_with(s));
            if let Some(s) = found {
                out.push(format!("'{s}"));
                i += 1 + s.len();
                continue;
            }
        }
        let start = i;
        if c.is_alphabetic() {
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
        } else if c.is_numeric() {
            i += 1;
        } else {
            while i < chars.len() && other(chars[i]) {
                i += 1;
            }
        }
        out.push(chars[start..i].iter().collect());
    }
    out
}

impl Tokenizer {
    pub fn load(dir: &Path) -> Result<Self> {
        let vocab: HashMap<String, i64> =
            serde_json::from_str(&std::fs::read_to_string(dir.join(VOCAB))?)?;
        let merges = std::fs::read_to_string(dir.join(MERGES))?;
        let ranks = merges
            .lines()
            .filter(|l| !l.starts_with("#version") && !l.trim().is_empty())
            .filter_map(|l| l.split_once(' '))
            .enumerate()
            .map(|(rank, (a, b))| ((a.to_string(), b.to_string()), rank))
            .collect();
        Ok(Self {
            vocab,
            ranks,
            bytes: byte_chars(),
        })
    }

    fn merge(&self, word: &str) -> Vec<String> {
        let mut parts: Vec<String> = word.chars().map(String::from).collect();
        if let Some(last) = parts.last_mut() {
            last.push_str("</w>");
        }
        loop {
            let best = (0..parts.len().saturating_sub(1))
                .filter_map(|k| {
                    self.ranks
                        .get(&(parts[k].clone(), parts[k + 1].clone()))
                        .map(|r| (*r, k))
                })
                .min();
            let Some((_, k)) = best else {
                return parts;
            };
            let joined = format!("{}{}", parts[k], parts[k + 1]);
            parts.splice(k..k + 2, [joined]);
        }
    }

    /// The 77 ids for some text: start, its pieces (at most 75), end, then
    /// the end id again as padding.
    pub fn encode(&self, text: &str) -> Vec<i64> {
        let clean = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let mut ids = vec![START];
        for w in words(&clean) {
            let mapped: String = w.bytes().map(|b| self.bytes[b as usize]).collect();
            for piece in self.merge(&mapped) {
                if let Some(id) = self.vocab.get(&piece) {
                    ids.push(*id);
                }
            }
        }
        ids.truncate(CONTEXT - 1);
        ids.push(END);
        ids.resize(CONTEXT, END);
        ids
    }
}

/// A small JPEG of a clip's frame at `at` (seconds of its file), at most
/// 320 pixels wide, kept in `cache/find/` and made once.
pub fn still(tools: &Tools, project: &Project, media_id: &str, at: f64) -> Result<PathBuf> {
    let item = project.media(media_id)?;
    let print: String = item
        .fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    let dir = project.dir.join("cache").join("find");
    let path = dir.join(format!(
        "{media_id}-{print}-{}.jpg",
        (at * 1000.0).round() as i64
    ));
    if path.is_file() {
        return Ok(path);
    }
    std::fs::create_dir_all(&dir)?;
    let partial = crate::util::temp_beside(&path, "jpg");
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-y", "-hide_banner", "-v", "error", "-nostdin", "-ss"])
        .arg(format!("{at:.3}"))
        .arg("-i")
        .arg(project.media_path(item))
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale='min(320,iw)':-2",
            "-q:v",
            "4",
        ])
        .arg(&partial);
    let made = crate::util::run(&mut cmd, "ffmpeg (find)");
    if made.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    made?;
    std::fs::rename(&partial, &path)?;
    Ok(path)
}

/// How alike two embeddings are (cosine), one of them stored as 8-bit.
pub fn score(query: &[f32], frame: &[i8]) -> f64 {
    query
        .iter()
        .zip(frame)
        .map(|(q, f)| (*q as f64) * (*f as f64) / 127.0)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_splits_as_clip_splits_it() {
        assert_eq!(
            words("it's a dog's 4k world!!"),
            ["it", "'s", "a", "dog", "'s", "4", "k", "world", "!!"]
        );
        assert_eq!(words("  "), Vec::<String>::new());
    }

    #[test]
    fn every_byte_has_its_own_character() {
        let chars = byte_chars();
        assert_eq!(chars.len(), 256);
        assert_eq!(chars[b'a' as usize], 'a');
        assert_eq!(chars[b' ' as usize], '\u{120}');
        let mut sorted = chars.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 256);
    }

    #[test]
    fn scores_compare_like_cosines() {
        let q = vec![1.0f32, 0.0];
        assert!((score(&q, &[127, 0]) - 1.0).abs() < 1e-9);
        assert!(score(&q, &[0, 127]).abs() < 1e-9);
    }
}
