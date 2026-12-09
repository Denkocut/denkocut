// SPDX-License-Identifier: AGPL-3.0-only
//! The notes aren't part of the edit, so the history doesn't refer to them.
//! Saving keeps the version before as `notes.previous.md`, so nothing
//! written is lost.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{invalid, Result};
use crate::util::write_atomic;

const FILE: &str = "notes.md";
const PREVIOUS: &str = "notes.previous.md";
/// Every agent reads the whole file with each new conversation.
pub const MAX_CHARS: usize = 4000;

#[derive(Debug, Clone, Serialize)]
pub struct Notes {
    /// The file, whether or not it exists yet.
    pub path: String,
    pub body: String,
}

fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

pub fn load(dir: &Path) -> Result<Notes> {
    let path = path_in(dir);
    let body = match fs::read_to_string(&path) {
        Ok(text) => text.trim_start_matches('\u{feff}').trim().to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    Ok(Notes {
        path: path.display().to_string(),
        body,
    })
}

/// Call with the history lock held.
pub fn save(dir: &Path, body: &str) -> Result<Notes> {
    let body = body.trim();
    if body.is_empty() {
        return Err(invalid(
            "the notes are empty: give their text, or use --clear to remove them",
        ));
    }
    let chars = body.chars().count();
    if chars > MAX_CHARS {
        return Err(invalid(format!(
            "the notes would be {chars} characters; keep them under {MAX_CHARS}: rewrite them shorter with --body, keeping what still holds"
        )));
    }
    keep_previous(dir)?;
    write_atomic(&path_in(dir), format!("{body}\n").as_bytes())?;
    load(dir)
}

/// Call with the history lock held.
pub fn add(dir: &Path, line: &str) -> Result<Notes> {
    let line = line.trim();
    if line.is_empty() {
        return Err(invalid("give the note to add"));
    }
    let now = load(dir)?.body;
    if now.is_empty() {
        save(dir, line)
    } else {
        save(dir, &format!("{now}\n{line}"))
    }
}

/// Call with the history lock held.
pub fn clear(dir: &Path) -> Result<Notes> {
    keep_previous(dir)?;
    match fs::remove_file(path_in(dir)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    load(dir)
}

fn keep_previous(dir: &Path) -> Result<()> {
    let now = path_in(dir);
    if now.is_file() {
        fs::copy(&now, dir.join(PREVIOUS))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("denkocut-notes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn none_until_written_then_lines_add_up() {
        let d = dir("add");
        assert_eq!(load(&d).unwrap().body, "");
        add(&d, "  Under 90 seconds.  ").unwrap();
        let notes = add(&d, "- Keep B-roll minimal.").unwrap();
        assert_eq!(notes.body, "Under 90 seconds.\n- Keep B-roll minimal.");
        assert_eq!(load(&d).unwrap().body, notes.body);
    }

    #[test]
    fn saving_and_clearing_keep_the_version_before() {
        let d = dir("previous");
        save(&d, "first").unwrap();
        save(&d, "second").unwrap();
        assert_eq!(
            fs::read_to_string(d.join(PREVIOUS)).unwrap().trim(),
            "first"
        );
        assert_eq!(clear(&d).unwrap().body, "");
        assert_eq!(
            fs::read_to_string(d.join(PREVIOUS)).unwrap().trim(),
            "second"
        );
        clear(&d).unwrap();
    }

    #[test]
    fn too_long_or_empty_is_refused_and_nothing_changes() {
        let d = dir("limits");
        save(&d, "keep").unwrap();
        let long = "x".repeat(MAX_CHARS + 1);
        assert!(save(&d, &long).unwrap_err().to_string().contains("4000"));
        assert!(add(&d, &"y".repeat(MAX_CHARS)).is_err());
        assert!(save(&d, "  ").is_err());
        assert!(add(&d, "").is_err());
        assert_eq!(load(&d).unwrap().body, "keep");
    }
}
