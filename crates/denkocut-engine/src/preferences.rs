// SPDX-License-Identifier: AGPL-3.0-only
//! One Markdown file beside the brand kit, used in every project and read
//! fresh every time, since the person can edit it by hand.
//!
//! Saving keeps the version before as `editing-preferences.previous.md`, so
//! a rewrite can always be undone by hand.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{invalid, Result};
use crate::util::write_atomic;

const FILE: &str = "editing-preferences.md";
const PREVIOUS: &str = "editing-preferences.previous.md";
const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct Preferences {
    pub set_up: bool,
    /// Whether or not the file exists yet.
    pub path: String,
    pub body: String,
}

fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// `dir` is the settings folder.
pub fn load_from(dir: &Path) -> Result<Preferences> {
    let path = path_in(dir);
    let body = match fs::read_to_string(&path) {
        Ok(text) => text.trim_start_matches('\u{feff}').trim().to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    Ok(Preferences {
        set_up: !body.is_empty(),
        path: path.display().to_string(),
        body,
    })
}

pub fn save_in(dir: &Path, body: &str) -> Result<Preferences> {
    let body = body.trim();
    if body.is_empty() {
        return Err(invalid(
            "the preferences are empty: give their text, or use --clear to remove them",
        ));
    }
    if body.len() > MAX_BYTES {
        return Err(invalid(format!(
            "the preferences are {} KB; keep them under {} KB",
            body.len() / 1024,
            MAX_BYTES / 1024
        )));
    }
    fs::create_dir_all(dir)?;
    keep_previous(dir)?;
    write_atomic(&path_in(dir), format!("{body}\n").as_bytes())?;
    load_from(dir)
}

pub fn clear_in(dir: &Path) -> Result<Preferences> {
    keep_previous(dir)?;
    match fs::remove_file(path_in(dir)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    load_from(dir)
}

fn keep_previous(dir: &Path) -> Result<()> {
    let now = path_in(dir);
    if now.is_file() {
        fs::copy(&now, dir.join(PREVIOUS))?;
    }
    Ok(())
}

/// None when they can't be read: an agent still works without them.
pub fn for_agents() -> Option<String> {
    let dir = crate::brand::config_dir().ok()?;
    let prefs = load_from(&dir).ok()?;
    prefs.set_up.then(|| instructions_block(&prefs.body))
}

pub fn instructions_block(body: &str) -> String {
    format!(
        "## The person's editing preferences\n\n\
         The person keeps these preferences for every video (`editing-preferences` shows them). \
         Follow them before any general editing guidance: DenkoCut's skills, playbooks and the defaults in this guide. \
         What the person asks for on this video wins over them.\n\n\
         <editing-preferences>\n{body}\n</editing-preferences>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("denkocut-prefs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn none_until_saved_then_the_text_without_its_edges() {
        let d = dir("save");
        assert!(!load_from(&d).unwrap().set_up);
        let saved = save_in(&d, "\n# Editing preferences\n\n- Keep pauses short.\n\n").unwrap();
        assert!(saved.set_up);
        assert_eq!(saved.body, "# Editing preferences\n\n- Keep pauses short.");
        assert_eq!(load_from(&d).unwrap().body, saved.body);
    }

    #[test]
    fn saving_and_clearing_keep_the_version_before() {
        let d = dir("previous");
        save_in(&d, "first").unwrap();
        save_in(&d, "second").unwrap();
        assert_eq!(
            fs::read_to_string(d.join(PREVIOUS)).unwrap().trim(),
            "first"
        );
        let cleared = clear_in(&d).unwrap();
        assert!(!cleared.set_up);
        assert_eq!(
            fs::read_to_string(d.join(PREVIOUS)).unwrap().trim(),
            "second"
        );
        assert!(!clear_in(&d).unwrap().set_up);
    }

    #[test]
    fn empty_and_oversized_text_is_turned_away() {
        let d = dir("bad");
        assert!(save_in(&d, "  \n ").is_err());
        assert!(save_in(&d, &"x".repeat(MAX_BYTES + 1)).is_err());
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn the_block_says_what_wins() {
        let block = instructions_block("- Cut fast.");
        assert!(block.contains("before any general editing guidance"));
        assert!(block.contains("What the person asks for on this video wins"));
        assert!(block.contains("- Cut fast."));
    }
}
