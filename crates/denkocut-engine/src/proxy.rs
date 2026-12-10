//! 540p H.264 with a keyframe every half second, so seeking anywhere is
//! quick. A proxy is named after its file's fingerprint, so a changed file
//! gets a new one.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{not_found, Result};
use crate::model::{MediaItem, MediaKind};
use crate::project::Project;
use crate::tools::Tools;
use crate::util::{command, run, temp_beside};

#[derive(Debug, Clone, Serialize)]
pub struct ProxyEntry {
    pub id: String,
    pub file: String,
    /// The proxy's full path, when it exists (or will, for a dry run).
    pub proxy: Option<String>,
    /// Made by this call (false when it already existed, and in a dry run).
    pub made: bool,
    /// In a dry run: it would be made.
    pub would_make: bool,
    /// Why there's no proxy (a still, a sound, a missing file).
    pub skipped: Option<String>,
}

/// Part of every proxy's name. Bump it when the recipe in [`make`] changes
/// what a proxy looks like: proxies with an older version are then not found
/// and are made again (the old files are left, as an open preview may still
/// be playing them).
///
/// 2: tagged as BT.709. Untagged H.264 is decoded with the BT.601 matrix by
/// browsers, while the grade and the export read footage as BT.709.
const RECIPE: u32 = 2;

/// Where a file's proxy lives: `<id>-<stamp>-v<recipe>.mp4`.
pub fn proxy_path(project: &Project, item: &MediaItem) -> PathBuf {
    let stamp: String = item
        .fingerprint
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    project
        .dir
        .join("proxies")
        .join(format!("{}-{stamp}-v{RECIPE}.mp4", item.id))
}

pub fn wants_proxy(item: &MediaItem) -> bool {
    item.kind == MediaKind::Video && !item.info.is_still_image && item.info.has_video
}

pub fn ensure(
    tools: &Tools,
    project: &Project,
    only: Option<&str>,
    force: bool,
    dry_run: bool,
    progress: &dyn Fn(&str),
) -> Result<Vec<ProxyEntry>> {
    let items: Vec<&MediaItem> = project
        .file
        .media
        .iter()
        .filter(|m| only.is_none_or(|id| m.id == id))
        .collect();
    if let Some(id) = only {
        if items.is_empty() {
            return Err(not_found(format!("no clip with id '{id}' in this project")));
        }
    }
    let todo = items
        .iter()
        .filter(|m| wants_proxy(m) && (force || !proxy_path(project, m).is_file()))
        .count();
    let mut done = 0;
    let mut out = Vec::new();
    for item in items {
        let mut entry = ProxyEntry {
            id: item.id.clone(),
            file: item.path.clone(),
            proxy: None,
            made: false,
            would_make: false,
            skipped: None,
        };
        if !wants_proxy(item) {
            entry.skipped = Some(match item.kind {
                MediaKind::Audio => "sound plays as it is".into(),
                MediaKind::Image => "a still shows as it is".into(),
                MediaKind::Video => "no moving picture".into(),
            });
            out.push(entry);
            continue;
        }
        let source = project.media_path(item);
        let target = proxy_path(project, item);
        if !source.is_file() {
            entry.skipped = Some("the file is missing".into());
            out.push(entry);
            continue;
        }
        let exists = target.is_file();
        if exists && !force {
            entry.proxy = Some(target.display().to_string());
            out.push(entry);
            continue;
        }
        if dry_run {
            entry.proxy = Some(target.display().to_string());
            entry.would_make = true;
            out.push(entry);
            continue;
        }
        done += 1;
        progress(&format!(
            "Making a preview copy of {} ({done} of {todo}) ...",
            item.path
        ));
        make(tools, &source, &target, force)?;
        entry.proxy = Some(target.display().to_string());
        entry.made = true;
        out.push(entry);
    }
    // A clip with its voice cleaned up, or one channel kept, previews with
    // that sound.
    let edit = project.edit()?;
    for entry in out.iter_mut() {
        let (Some(proxy), Some(t)) = (&entry.proxy, crate::voice::treatment(&edit, &entry.id))
        else {
            continue;
        };
        let proxy = PathBuf::from(proxy);
        let cleaned = proxy.with_extension(format!(
            "{}-c{}.mp4",
            crate::voice::key(&t),
            crate::voice::RECIPE
        ));
        if !cleaned.is_file() {
            if dry_run {
                entry.would_make = true;
            } else {
                let sound = crate::voice::ensure(tools, project, &t, progress)?;
                with_sound(tools, &proxy, &sound, &cleaned)?;
                entry.made = true;
            }
        }
        entry.proxy = Some(cleaned.display().to_string());
    }
    Ok(out)
}

/// A proxy's picture with other sound: the picture copied as it is, the
/// sound encoded as the proxy's is. Written beside the target and renamed.
fn with_sound(tools: &Tools, proxy: &Path, sound: &Path, target: &Path) -> Result<()> {
    let partial = temp_beside(target, "part");
    let mut cmd = command(tools.ffmpeg()?);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(proxy)
        .arg("-i")
        .arg(sound)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-ac",
            "2",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(&partial);
    let result = run(&mut cmd, "ffmpeg (preview copy)");
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result?;
    fs::rename(&partial, target)?;
    Ok(())
}

/// Written under a name of its own beside the target and renamed when it's
/// complete, so a half-made proxy is never
/// played and two processes making the same one don't write the same file.
/// If the target appeared meanwhile (another process made it), that one is
/// kept unless `replace`.
fn make(tools: &Tools, source: &Path, target: &Path, replace: bool) -> Result<()> {
    let ffmpeg = tools.ffmpeg()?;
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let partial = temp_beside(target, "part");
    let mut cmd = command(ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(source)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-vf",
            &format!(
                "scale=w=-2:h='min(540,ih)',format=yuv420p,{}",
                crate::render::REC709_FRAMES
            ),
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "26",
            "-g",
            "15",
            "-keyint_min",
            "15",
            "-sc_threshold",
            "0",
            // The picture's values pass through as they are, tagged BT.709:
            // how the grade and the export read them.
            "-color_range",
            "tv",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-colorspace",
            "bt709",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-ac",
            "2",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(&partial);
    let result = run(&mut cmd, "ffmpeg (preview copy)");
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result?;
    finish(&partial, target, replace)
}

fn finish(partial: &Path, target: &Path, replace: bool) -> Result<()> {
    if !replace && target.is_file() {
        fs::remove_file(partial)?;
        return Ok(());
    }
    if let Err(e) = fs::rename(partial, target) {
        let _ = fs::remove_file(partial);
        // Another process's copy got there first: keep it.
        if replace || !target.is_file() {
            return Err(e.into());
        }
    }
    Ok(())
}
