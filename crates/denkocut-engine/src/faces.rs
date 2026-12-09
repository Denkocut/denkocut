// SPDX-License-Identifier: AGPL-3.0-only
//! Faces in a video, found on this computer: once a second, the faces in the
//! picture and where they are. Nothing leaves the computer and no image is
//! kept, only boxes. Cached in `index/faces-<id>-<fingerprint>.json`.
//!
//! The detector is YuNet (OpenCV Zoo, MIT licence), a small ONNX model run
//! with tract (pure Rust). Its outputs, for strides 8, 16 and 32, are a class
//! score, an objectness score and a box per cell of the input grid.

use std::io::Read;
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;

use crate::error::{failed, invalid, tool_missing, Error, Result};
use crate::model::MediaKind;
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, last_lines, round3, write_json};

/// Changes when the analysis changes, so old caches aren't reused.
const RECIPE: &str = "faces-2";
/// Seconds between the frames looked at.
pub const EVERY: f64 = 1.0;
/// The model's input is this many pixels square: frames are looked at with
/// their longer side this long, the rest padded with black.
const SIDE: u32 = 640;
/// Scores below this aren't faces.
const SCORE: f32 = 0.6;
/// Boxes overlapping more than this (intersection over union) are one face.
const SAME_FACE: f32 = 0.3;
/// At most this many faces per frame, largest first.
const MOST: usize = 4;

/// A face, as fractions of the picture: `x`, `y` its top left corner, `w`,
/// `h` its size, `score` how sure (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub score: f64,
}

impl Face {
    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// The faces in one frame, `t` seconds into the file, largest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub t: f64,
    pub faces: Vec<Face>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Faces {
    pub recipe: String,
    /// Seconds between samples.
    pub every: f64,
    pub samples: Vec<Sample>,
}

impl Faces {
    /// The samples from `from` to `to` (seconds of the file); the nearest
    /// one when none falls inside a short stretch.
    fn within(&self, from: f64, to: f64) -> Vec<&Sample> {
        let inside: Vec<&Sample> = self
            .samples
            .iter()
            .filter(|s| s.t >= from - 1e-6 && s.t <= to + 1e-6)
            .collect();
        if !inside.is_empty() {
            return inside;
        }
        let mid = (from + to) / 2.0;
        self.samples
            .iter()
            .filter(|s| (s.t - mid).abs() <= self.every)
            .min_by(|a, b| (a.t - mid).abs().total_cmp(&(b.t - mid).abs()))
            .into_iter()
            .collect()
    }

    /// Where the main face is from `from` to `to`: the median of the largest
    /// face's box over the frames that have one. None when no frame there
    /// has a face.
    pub fn main_face(&self, from: f64, to: f64) -> Option<Face> {
        let found: Vec<Face> = self
            .within(from, to)
            .iter()
            .filter_map(|s| s.faces.first().copied())
            .collect();
        if found.is_empty() {
            return None;
        }
        let median = |pick: fn(&Face) -> f64| {
            let mut v: Vec<f64> = found.iter().map(pick).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        Some(Face {
            x: median(|f| f.x),
            y: median(|f| f.y),
            w: median(|f| f.w),
            h: median(|f| f.h),
            score: median(|f| f.score),
        })
    }
}

/// Where a face lands in the output frame, as fractions of it: the picture
/// (`picture`, its size as shown) letterboxed into the frame (`fit`) or
/// filling it, cropped on this face as a fill render crops (render.rs).
pub fn in_frame(face: &Face, picture: (u32, u32), (w, h): (u32, u32), fit: &str) -> Face {
    let (pw, ph) = (picture.0 as f64, picture.1 as f64);
    let (fw, fh) = (w as f64, h as f64);
    let k = if fit == "fill" {
        (fw / pw).max(fh / ph)
    } else {
        (fw / pw).min(fh / ph)
    };
    let (sw, sh) = (pw * k, ph * k);
    let (cx, cy) = face.centre();
    let (left, top) = if fit == "fill" {
        (
            -(cx * sw - fw / 2.0).clamp(0.0, sw - fw),
            -(cy * sh - fh * 0.4).clamp(0.0, sh - fh),
        )
    } else {
        ((fw - sw) / 2.0, (fh - sh) / 2.0)
    };
    Face {
        x: (left + face.x * sw) / fw,
        y: (top + face.y * sh) / fh,
        w: face.w * sw / fw,
        h: face.h * sh / fh,
        score: face.score,
    }
}

fn cache_path(project: &Project, media_id: &str) -> Result<std::path::PathBuf> {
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
        .join(format!("faces-{media_id}-{print}.json")))
}

pub fn cached(project: &Project, media_id: &str) -> Option<Faces> {
    let text = std::fs::read_to_string(cache_path(project, media_id).ok()?).ok()?;
    serde_json::from_str::<Faces>(&text)
        .ok()
        .filter(|f| f.recipe == RECIPE)
}

pub fn ensure(
    tools: &Tools,
    project: &Project,
    media_id: &str,
    progress: &dyn Fn(&str),
) -> Result<Faces> {
    let item = project.media(media_id)?;
    if item.kind != MediaKind::Video || !item.info.has_video {
        return Err(invalid(format!(
            "{media_id} isn't a video: faces are found in videos"
        )));
    }
    if let Some(found) = cached(project, media_id) {
        return Ok(found);
    }
    let model_path = tools.face_model()?;
    let (w, h) = frame_size(item.info.width, item.info.height)?;
    progress(&format!("Looking for faces in {} ...", item.path));
    let detector = Detector::load(model_path, w, h)?;
    let samples = scan(tools, &project.media_path(item), (w, h), &detector)?;
    let faces = Faces {
        recipe: RECIPE.into(),
        every: EVERY,
        samples,
    };
    std::fs::create_dir_all(project.dir.join("index"))?;
    write_json(&cache_path(project, media_id)?, &faces)?;
    Ok(faces)
}

/// The size the frames are looked at: their longer side `SIDE` long, their
/// shape as shown (probe's size is already turned for a rotated file, and
/// FFmpeg turns the frames), both even.
fn frame_size(width: Option<u32>, height: Option<u32>) -> Result<(u32, u32)> {
    let (Some(w), Some(h)) = (width, height) else {
        return Err(invalid("the video's picture size is unknown"));
    };
    let k = SIDE as f64 / w.max(h) as f64;
    let even = |x: u32| ((x as f64 * k).round() as u32).clamp(2, SIDE) / 2 * 2;
    Ok((even(w), even(h)))
}

fn scan(
    tools: &Tools,
    path: &std::path::Path,
    (w, h): (u32, u32),
    detector: &Detector,
) -> Result<Vec<Sample>> {
    let mut child = command(tools.ffmpeg()?)
        .args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-vf"])
        .arg(format!("fps=1/{EVERY},scale={w}:{h}"))
        .args(["-f", "rawvideo", "-pix_fmt", "bgr24", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tool_missing(format!("could not start ffmpeg: {e}")))?;
    let mut samples = Vec::new();
    let frame_bytes = (w * h * 3) as usize;
    let mut frame = vec![0u8; frame_bytes];
    if let Some(mut stdout) = child.stdout.take() {
        let mut k = 0usize;
        while stdout.read_exact(&mut frame).is_ok() {
            samples.push(Sample {
                t: round3(k as f64 * EVERY),
                faces: detector.detect(&frame)?,
            });
            k += 1;
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::ToolFailed {
            tool: "ffmpeg (faces)".into(),
            code: out.status.code(),
            stderr: last_lines(&String::from_utf8_lossy(&out.stderr), 15),
        });
    }
    Ok(samples)
}

type Plan = std::sync::Arc<TypedRunnableModel>;

struct Detector {
    plan: Plan,
    /// The frame's size, and the input's (`SIDE` square).
    size: (usize, usize),
    padded: (usize, usize),
    /// For each stride, which outputs hold its class, objectness and box.
    outputs: Vec<(usize, [usize; 3])>,
}

fn model_error(e: impl std::fmt::Display) -> Error {
    failed(format!("the face model couldn't run: {e:#}"))
}

impl Detector {
    fn load(path: &std::path::Path, w: u32, h: u32) -> Result<Self> {
        let (pw, ph) = (SIDE as usize, SIDE as usize);
        let model = tract_onnx::onnx()
            .model_for_path(path)
            .map_err(model_error)?
            .with_input_fact(0, f32::fact([1, 3, ph, pw]).into())
            .map_err(model_error)?;
        // Outputs are labelled cls_8, obj_8, bbox_8, kps_8 and so on.
        let names: Vec<String> = model
            .output_outlets()
            .map_err(model_error)?
            .iter()
            .map(|o| {
                model
                    .outlet_label(*o)
                    .map(str::to_string)
                    .unwrap_or_else(|| model.node(o.node).name.clone())
            })
            .collect();
        let find = |name: String| {
            names
                .iter()
                .position(|n| *n == name)
                .ok_or_else(|| {
                    failed(format!(
                        "the face model has no output {name} (it has {}): use face_detection_yunet_2023mar.onnx",
                        names.join(", ")
                    ))
                })
        };
        let mut outputs = Vec::new();
        for stride in [8usize, 16, 32] {
            outputs.push((
                stride,
                [
                    find(format!("cls_{stride}"))?,
                    find(format!("obj_{stride}"))?,
                    find(format!("bbox_{stride}"))?,
                ],
            ));
        }
        let plan = model
            .into_optimized()
            .map_err(model_error)?
            .into_runnable()
            .map_err(model_error)?;
        Ok(Self {
            plan,
            size: (w as usize, h as usize),
            padded: (pw, ph),
            outputs,
        })
    }

    /// The faces in one BGR frame, largest first.
    fn detect(&self, bgr: &[u8]) -> Result<Vec<Face>> {
        let (w, h) = self.size;
        let (pw, ph) = self.padded;
        // Planar BGR as floats 0 to 255, padded with black to the right and below.
        let mut input = vec![0f32; 3 * ph * pw];
        for y in 0..h {
            for x in 0..w {
                let px = (y * w + x) * 3;
                for c in 0..3 {
                    input[c * ph * pw + y * pw + x] = bgr[px + c] as f32;
                }
            }
        }
        let tensor = tract_ndarray::Array4::from_shape_vec((1, 3, ph, pw), input)
            .map_err(model_error)?
            .into_tensor();
        let result = self.plan.run(tvec!(tensor.into())).map_err(model_error)?;
        let mut found: Vec<(f32, [f32; 4])> = Vec::new();
        for (stride, [cls, obj, bbox]) in &self.outputs {
            let view = |k: usize| -> Result<Vec<f32>> {
                Ok(result[k]
                    .to_plain_array_view::<f32>()
                    .map_err(model_error)?
                    .iter()
                    .copied()
                    .collect())
            };
            let (cls, obj, bbox) = (view(*cls)?, view(*obj)?, view(*bbox)?);
            let cols = pw / stride;
            for (i, (c, o)) in cls.iter().zip(obj).enumerate() {
                let score = (c.clamp(0.0, 1.0) * o.clamp(0.0, 1.0)).sqrt();
                if score < SCORE {
                    continue;
                }
                let (row, col) = ((i / cols) as f32, (i % cols) as f32);
                let s = *stride as f32;
                let b = &bbox[i * 4..i * 4 + 4];
                let (cx, cy) = ((col + b[0]) * s, (row + b[1]) * s);
                let (bw, bh) = (b[2].exp() * s, b[3].exp() * s);
                found.push((score, [cx - bw / 2.0, cy - bh / 2.0, bw, bh]));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut kept: Vec<(f32, [f32; 4])> = Vec::new();
        for f in found {
            if kept.iter().all(|k| iou(&k.1, &f.1) <= SAME_FACE) {
                kept.push(f);
            }
        }
        let (fw, fh) = (w as f64, h as f64);
        let mut faces: Vec<Face> = kept
            .into_iter()
            .map(|(score, [x, y, bw, bh])| {
                let x0 = (x as f64).clamp(0.0, fw);
                let y0 = (y as f64).clamp(0.0, fh);
                let x1 = ((x + bw) as f64).clamp(0.0, fw);
                let y1 = ((y + bh) as f64).clamp(0.0, fh);
                Face {
                    x: round3(x0 / fw),
                    y: round3(y0 / fh),
                    w: round3((x1 - x0) / fw),
                    h: round3((y1 - y0) / fh),
                    score: round3(score as f64),
                }
            })
            .filter(|f| f.w > 0.0 && f.h > 0.0)
            .collect();
        faces.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
        faces.truncate(MOST);
        Ok(faces)
    }
}

/// Intersection over union of two boxes (x, y, w, h).
fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    let inter = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let union = a[2] * a[3] + b[2] * b[3] - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(x: f64, w: f64) -> Face {
        Face {
            x,
            y: 0.2,
            w,
            h: 0.3,
            score: 0.9,
        }
    }

    #[test]
    fn the_main_face_is_the_median_of_the_largest_in_each_frame() {
        let faces = Faces {
            recipe: RECIPE.into(),
            every: 1.0,
            samples: vec![
                Sample {
                    t: 0.0,
                    faces: vec![face(0.1, 0.2)],
                },
                Sample {
                    t: 1.0,
                    faces: vec![face(0.3, 0.2), face(0.8, 0.05)],
                },
                Sample {
                    t: 2.0,
                    faces: vec![],
                },
                Sample {
                    t: 3.0,
                    faces: vec![face(0.2, 0.2)],
                },
                Sample {
                    t: 9.0,
                    faces: vec![face(0.7, 0.2)],
                },
            ],
        };
        assert_eq!(faces.main_face(0.0, 3.0).unwrap().x, 0.2);
        assert_eq!(faces.main_face(8.6, 8.8).unwrap().x, 0.7);
        assert!(faces.main_face(2.0, 2.0).is_none());
        assert!(faces.main_face(5.0, 6.0).is_none());
    }

    #[test]
    fn frames_keep_their_shape_as_shown() {
        assert_eq!(frame_size(Some(1920), Some(1080)).unwrap(), (640, 360));
        // A phone clip recorded on its side: probe gives the size as shown.
        assert_eq!(frame_size(Some(1080), Some(1920)).unwrap(), (360, 640));
        assert_eq!(frame_size(Some(320), Some(240)).unwrap(), (640, 480));
    }

    #[test]
    fn overlapping_boxes_measure_their_overlap() {
        assert_eq!(iou(&[0.0, 0.0, 2.0, 2.0], &[0.0, 0.0, 2.0, 2.0]), 1.0);
        assert_eq!(iou(&[0.0, 0.0, 1.0, 1.0], &[2.0, 2.0, 1.0, 1.0]), 0.0);
    }
}
