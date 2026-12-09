// SPDX-License-Identifier: AGPL-3.0-only
//! Kept in `.denkocut/cache/posters/`, named after the file's fingerprint,
//! so a changed file gets a new one.

use std::fs;
use std::path::PathBuf;

use crate::error::{invalid, Result};
use crate::model::MediaKind;
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, run, temp_beside};

/// The long edge of a poster, in pixels: twice the thumbnail's.
const EDGE: u32 = 240;

/// A video's poster is a frame a tenth of the way in (at most 2 s), where
/// the picture has usually started; a still's is the still.
pub fn poster(tools: &Tools, project: &Project, media_id: &str) -> Result<PathBuf> {
    let item = project.media(media_id)?;
    if item.kind == MediaKind::Audio {
        return Err(invalid(format!(
            "{media_id} is a sound file, so it has no picture"
        )));
    }
    let time = if item.kind == MediaKind::Image {
        0.0
    } else {
        (item.info.duration * 0.1).min(2.0)
    };
    let print: String = item
        .fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    let dir = project.dir.join("cache").join("posters");
    let path = dir.join(format!("{media_id}-{print}-{EDGE}.jpg"));
    if path.is_file() {
        return Ok(path);
    }
    fs::create_dir_all(&dir)?;
    let part = temp_beside(&path, "part.jpg");
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"]);
    if time > 0.0 {
        cmd.args(["-ss", &format!("{time:.3}")]);
    }
    cmd.arg("-i").arg(project.media_path(item)).args([
        "-frames:v",
        "1",
        "-vf",
        &format!("scale={EDGE}:{EDGE}:force_original_aspect_ratio=decrease"),
        "-q:v",
        "5",
        "-f",
        "image2",
    ]);
    cmd.arg(&part);
    run(&mut cmd, "ffmpeg (poster)")?;
    fs::rename(&part, &path)?;
    Ok(path)
}
