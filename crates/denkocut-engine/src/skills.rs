//! Skills the person writes: their own way of doing a job ("my weekly show",
//! "a product teaser"), as a plain `SKILL.md` that any agent can read and
//! follow, whichever tool runs it. Each lives in a folder of its own named
//! after it, with a short header:
//!
//! ```text
//! ---
//! name: weekly-show
//! description: Cut a weekly show episode the way I like it
//! ---
//!
//! The steps, in plain words.
//! ```
//!
//! Personal skills sit in this computer's DenkoCut folder (brand.rs's
//! `config_dir`, under `skills/`) and work in every project; a project's own
//! sit in `<folder>/.denkocut/skills/` and travel with it. A project skill
//! wins over a personal one of the same name. People edit the files by hand
//! too: they're read fresh every time.
//!
//! DenkoCut's own skills are built in (the editing, B-roll, colour, caption
//! and sound tastes), from the Claude Code plugin's files, so every
//! agent gets the same text whatever runs it. A person's skill of the same name wins over one of them.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{invalid, not_found, Result};
use crate::project::Project;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// This computer's, for every project.
    Personal,
    /// One project's, kept with it.
    Project,
    /// DenkoCut's own, built into the engine.
    Builtin,
}

/// DenkoCut's own skills: a name, then its files. The first file is the
/// skill itself; the others are its parts (`show --part`).
type Files = &'static [(&'static str, &'static str)];
const BUILT_IN: &[(&str, Files)] = &[
    (
        "editing-taste",
        &[
            (
                "SKILL",
                include_str!("../../../plugins/denkocut/skills/editing-taste/SKILL.md"),
            ),
            (
                "review",
                include_str!("../../../plugins/denkocut/skills/editing-taste/review.md"),
            ),
            (
                "playbooks/documentary",
                include_str!(
                    "../../../plugins/denkocut/skills/editing-taste/playbooks/documentary.md"
                ),
            ),
            (
                "playbooks/explainer",
                include_str!(
                    "../../../plugins/denkocut/skills/editing-taste/playbooks/explainer.md"
                ),
            ),
            (
                "playbooks/interview",
                include_str!(
                    "../../../plugins/denkocut/skills/editing-taste/playbooks/interview.md"
                ),
            ),
            (
                "playbooks/screen-tutorial",
                include_str!(
                    "../../../plugins/denkocut/skills/editing-taste/playbooks/screen-tutorial.md"
                ),
            ),
            (
                "playbooks/short",
                include_str!("../../../plugins/denkocut/skills/editing-taste/playbooks/short.md"),
            ),
            (
                "playbooks/vlog",
                include_str!("../../../plugins/denkocut/skills/editing-taste/playbooks/vlog.md"),
            ),
            (
                "playbooks/voice-over",
                include_str!(
                    "../../../plugins/denkocut/skills/editing-taste/playbooks/voice-over.md"
                ),
            ),
        ],
    ),
    (
        "broll-taste",
        &[
            (
                "SKILL",
                include_str!("../../../plugins/denkocut/skills/broll-taste/SKILL.md"),
            ),
            (
                "text",
                include_str!("../../../plugins/denkocut/skills/broll-taste/text.md"),
            ),
            (
                "looks",
                include_str!("../../../plugins/denkocut/skills/broll-taste/looks.md"),
            ),
            (
                "kinds",
                include_str!("../../../plugins/denkocut/skills/broll-taste/kinds.md"),
            ),
            (
                "drawings",
                include_str!("../../../plugins/denkocut/skills/broll-taste/drawings.md"),
            ),
            (
                "cards",
                include_str!("../../../plugins/denkocut/skills/broll-taste/cards.md"),
            ),
            (
                "review",
                include_str!("../../../plugins/denkocut/skills/broll-taste/review.md"),
            ),
        ],
    ),
    (
        "color-taste",
        &[
            (
                "SKILL",
                include_str!("../../../plugins/denkocut/skills/color-taste/SKILL.md"),
            ),
            (
                "looks",
                include_str!("../../../plugins/denkocut/skills/color-taste/looks.md"),
            ),
            (
                "review",
                include_str!("../../../plugins/denkocut/skills/color-taste/review.md"),
            ),
        ],
    ),
    (
        "caption-taste",
        &[
            (
                "SKILL",
                include_str!("../../../plugins/denkocut/skills/caption-taste/SKILL.md"),
            ),
            (
                "styles",
                include_str!("../../../plugins/denkocut/skills/caption-taste/styles.md"),
            ),
            (
                "review",
                include_str!("../../../plugins/denkocut/skills/caption-taste/review.md"),
            ),
        ],
    ),
    (
        "sound-taste",
        &[
            (
                "SKILL",
                include_str!("../../../plugins/denkocut/skills/sound-taste/SKILL.md"),
            ),
            (
                "music",
                include_str!("../../../plugins/denkocut/skills/sound-taste/music.md"),
            ),
            (
                "review",
                include_str!("../../../plugins/denkocut/skills/sound-taste/review.md"),
            ),
        ],
    ),
];

fn built_in(name: &str, with_body: bool) -> Option<Skill> {
    let (_, files) = BUILT_IN.iter().find(|(n, _)| *n == name)?;
    let (_, description, body) = parse(files[0].1);
    Some(Skill {
        name: name.to_string(),
        description,
        scope: Scope::Builtin,
        path: String::new(),
        body: with_body.then_some(body),
        parts: files[1..].iter().map(|(p, _)| p.to_string()).collect(),
    })
}

/// One of a built-in skill's other files, such as `playbooks/interview`.
pub fn part(name: &str, part: &str) -> Result<String> {
    let Some((_, files)) = BUILT_IN.iter().find(|(n, _)| *n == name) else {
        return Err(not_found(format!(
            "only DenkoCut's own skills have parts, and {name} isn't one of them"
        )));
    };
    let part = part.trim().trim_end_matches(".md");
    files[1..]
        .iter()
        .find(|(p, _)| *p == part)
        .map(|(_, text)| text.trim_start_matches('\u{feff}').trim().to_string())
        .ok_or_else(|| {
            let names: Vec<&str> = files[1..].iter().map(|(p, _)| *p).collect();
            not_found(format!(
                "{name} has no part {part}. Its parts: {}",
                names.join(", ")
            ))
        })
}

#[derive(Debug, Clone, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub scope: Scope,
    pub path: String,
    /// The instructions, after the header (left out of lists).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// A built-in skill's other files, read with `show --part`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
}

const MAX_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 300;
const MAX_BODY: usize = 64 * 1024;

pub fn personal_folder() -> Result<PathBuf> {
    Ok(crate::brand::config_dir()?.join("skills"))
}

pub struct Places<'a> {
    pub personal: PathBuf,
    pub project: Option<&'a Project>,
}

fn folder(scope: Scope, at: &Places) -> Result<PathBuf> {
    match scope {
        Scope::Personal => Ok(at.personal.clone()),
        Scope::Project => at
            .project
            .map(|p| p.dir.join("skills"))
            .ok_or_else(|| invalid("a project skill needs the project folder")),
        Scope::Builtin => Err(invalid("DenkoCut's own skills can't be changed")),
    }
}

/// A skill's name: lowercase letters, digits and dashes, starting with a
/// letter or digit, so it's one plain folder name everywhere.
pub fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "a skill's name is up to {MAX_NAME} lowercase letters, digits and dashes, such as weekly-show"
        )))
    }
}

/// The header's name and description, and the text after it. A file with
/// no header is all body.
fn parse(text: &str) -> (Option<String>, String, String) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---") else {
        return (None, String::new(), text.trim().to_string());
    };
    let Some(end) = rest.find("\n---") else {
        return (None, String::new(), text.trim().to_string());
    };
    let (mut name, mut description) = (None, String::new());
    for line in rest[..end].lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_string();
        match key.trim() {
            "name" => name = Some(value),
            "description" => description = value,
            _ => {}
        }
    }
    let body = rest[end + 4..].trim_start_matches(['-']).trim().to_string();
    (name, description, body)
}

fn read(dir: &Path, scope: Scope, with_body: bool) -> Option<Skill> {
    let path = dir.join("SKILL.md");
    let text = fs::read_to_string(&path).ok()?;
    let folder_name = dir.file_name()?.to_string_lossy().to_string();
    let (name, description, body) = parse(&text);
    Some(Skill {
        name: name
            .filter(|n| check_name(n).is_ok())
            .unwrap_or(folder_name),
        description,
        scope,
        path: path.display().to_string(),
        body: with_body.then_some(body),
        parts: Vec::new(),
    })
}

/// Every skill there is, project ones first, then personal, then built in,
/// by name. One with the name of a skill listed before it is left out.
pub fn list(at: &Places) -> Result<Vec<Skill>> {
    let mut out: Vec<Skill> = Vec::new();
    for scope in [Scope::Project, Scope::Personal] {
        let Ok(dir) = folder(scope, at) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut found: Vec<Skill> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| read(&e.path(), scope, false))
            .filter(|s| !out.iter().any(|o| o.name == s.name))
            .collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        out.extend(found);
    }
    for (name, _) in BUILT_IN {
        if !out.iter().any(|o| o.name == *name) {
            out.extend(built_in(name, false));
        }
    }
    Ok(out)
}

/// One skill with its instructions: the project's when there's one of that
/// name, else the personal one, else a built-in one.
pub fn show(at: &Places, name: &str) -> Result<Skill> {
    check_name(name)?;
    for scope in [Scope::Project, Scope::Personal] {
        if let Ok(dir) = folder(scope, at) {
            if let Some(skill) = read(&dir.join(name), scope, true) {
                return Ok(skill);
            }
        }
    }
    if let Some(skill) = built_in(name, true) {
        return Ok(skill);
    }
    Err(not_found(format!(
        "there's no skill called {name}; `skill --action list` shows the ones there are"
    )))
}

/// Write a skill (a new one, or over one of the same name in that scope).
pub fn save(at: &Places, scope: Scope, name: &str, description: &str, body: &str) -> Result<Skill> {
    check_name(name)?;
    let description = description.trim();
    if description.is_empty() || description.len() > MAX_DESCRIPTION || description.contains('\n') {
        return Err(invalid(format!(
            "give a --description of one line, up to {MAX_DESCRIPTION} characters: what the skill is for, so an agent knows when to use it"
        )));
    }
    let body = body.trim();
    if body.is_empty() || body.len() > MAX_BODY {
        return Err(invalid(format!(
            "give the skill's instructions (--body or --file), up to {} KB",
            MAX_BODY / 1024
        )));
    }
    let dir = folder(scope, at)?.join(name);
    fs::create_dir_all(&dir)?;
    let text = format!("---\nname: {name}\ndescription: {description}\n---\n\n{body}\n");
    let path = dir.join("SKILL.md");
    let partial = crate::util::temp_beside(&path, "tmp");
    fs::write(&partial, text)?;
    fs::rename(&partial, &path)?;
    read(&dir, scope, true).ok_or_else(|| not_found("the skill couldn't be read back"))
}

pub fn remove(at: &Places, scope: Scope, name: &str) -> Result<()> {
    check_name(name)?;
    let dir = folder(scope, at)?.join(name);
    if !dir.join("SKILL.md").is_file() {
        return Err(not_found(format!(
            "there's no {} skill called {name}",
            match scope {
                Scope::Personal => "personal",
                Scope::Project => "project",
                Scope::Builtin => "built-in",
            }
        )));
    }
    fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_gives_the_name_and_description_and_the_rest_is_the_body() {
        let (name, description, body) = parse(
            "---\nname: weekly-show\ndescription: \"Cut it my way\"\n---\n\n1. Cut the pauses.\n",
        );
        assert_eq!(name.as_deref(), Some("weekly-show"));
        assert_eq!(description, "Cut it my way");
        assert_eq!(body, "1. Cut the pauses.");
        let (name, _, body) = parse("Just steps.");
        assert_eq!((name, body.as_str()), (None, "Just steps."));
    }

    #[test]
    fn names_are_one_plain_folder_name() {
        assert!(check_name("weekly-show-2").is_ok());
        for bad in ["", "-x", "Weekly", "a/b", "..", "a b"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn skills_are_saved_listed_shown_and_removed() {
        let dir = std::env::temp_dir().join(format!("denkocut-skills-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = Places {
            personal: dir.clone(),
            project: None,
        };
        save(
            &at,
            Scope::Personal,
            "teaser",
            "A 30 s product teaser",
            "Open on the product.",
        )
        .unwrap();
        let all = list(&at).unwrap();
        assert_eq!(all.len(), 1 + BUILT_IN.len());
        assert_eq!(all[0].description, "A 30 s product teaser");
        assert!(all[1..].iter().all(|s| s.scope == Scope::Builtin));
        assert!(all[0].body.is_none());
        assert_eq!(
            show(&at, "teaser").unwrap().body.as_deref(),
            Some("Open on the product.")
        );
        assert!(save(&at, Scope::Personal, "teaser", "two\nlines", "x").is_err());
        remove(&at, Scope::Personal, "teaser").unwrap();
        assert!(show(&at, "teaser").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_editing_taste_is_built_in_with_its_parts_and_a_persons_own_wins() {
        let dir = std::env::temp_dir().join(format!("denkocut-taste-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = Places {
            personal: dir.clone(),
            project: None,
        };
        let taste = show(&at, "editing-taste").unwrap();
        assert_eq!(taste.scope, Scope::Builtin);
        assert!(taste.body.unwrap().starts_with("# Editing taste"));
        assert!(taste.description.starts_with("Editing taste"));
        assert!(taste.parts.contains(&"playbooks/interview".to_string()));
        // Every part a skill names is one that skill has: its own, or the
        // one in the `--name` just before it.
        let word = |s: &str| -> String {
            s.chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '/' || *c == '-')
                .collect()
        };
        for (name, files) in BUILT_IN {
            for (_, text) in files.iter() {
                let mut pieces = text.split("--part ");
                let mut before = pieces.next().unwrap_or_default();
                for found in pieces {
                    let p = word(found);
                    let owner = match before.rsplit_once("--name ") {
                        Some((_, n)) if !n.contains('`') => word(n),
                        _ => name.to_string(),
                    };
                    before = found;
                    if p.is_empty() || p.ends_with('/') {
                        continue;
                    }
                    assert!(
                        part(&owner, &p).is_ok(),
                        "{name} names a part {owner} lacks: {p}"
                    );
                }
            }
        }
        assert!(part("editing-taste", "review.md").unwrap().starts_with('#'));
        assert!(part("editing-taste", "../SKILL").is_err());
        assert!(part("weekly-show", "review").is_err());
        assert!(remove(&at, Scope::Builtin, "editing-taste").is_err());
        save(&at, Scope::Personal, "editing-taste", "Mine", "My way.").unwrap();
        assert_eq!(show(&at, "editing-taste").unwrap().scope, Scope::Personal);
        assert_eq!(list(&at).unwrap().len(), BUILT_IN.len());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_broll_taste_is_built_in_with_its_parts() {
        let dir = std::env::temp_dir().join(format!("denkocut-broll-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = Places {
            personal: dir.clone(),
            project: None,
        };
        let broll = show(&at, "broll-taste").unwrap();
        assert_eq!(broll.scope, Scope::Builtin);
        assert!(broll.body.unwrap().starts_with("# B-roll taste"));
        assert!(broll.description.starts_with("B-roll and graphics taste"));
        for p in ["text", "looks", "kinds", "drawings", "cards", "review"] {
            assert!(broll.parts.contains(&p.to_string()), "{p}");
            assert!(part("broll-taste", p).unwrap().starts_with('#'), "{p}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_color_taste_is_built_in_with_its_parts() {
        let dir = std::env::temp_dir().join(format!("denkocut-color-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = Places {
            personal: dir.clone(),
            project: None,
        };
        let color = show(&at, "color-taste").unwrap();
        assert_eq!(color.scope, Scope::Builtin);
        assert!(color.body.unwrap().starts_with("# Colour taste"));
        assert!(color.description.starts_with("Colour taste"));
        for p in ["looks", "review"] {
            assert!(color.parts.contains(&p.to_string()), "{p}");
            assert!(part("color-taste", p).unwrap().starts_with('#'), "{p}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_caption_taste_is_built_in_with_its_parts() {
        let dir = std::env::temp_dir().join(format!("denkocut-caption-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = Places {
            personal: dir.clone(),
            project: None,
        };
        let captions = show(&at, "caption-taste").unwrap();
        assert_eq!(captions.scope, Scope::Builtin);
        assert!(captions.body.unwrap().starts_with("# Caption taste"));
        assert!(captions.description.starts_with("Caption taste"));
        for p in ["styles", "review"] {
            assert!(captions.parts.contains(&p.to_string()), "{p}");
            assert!(part("caption-taste", p).unwrap().starts_with('#'), "{p}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_sound_taste_is_built_in_with_its_parts() {
        let dir = std::env::temp_dir().join(format!("denkocut-sound-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = Places {
            personal: dir.clone(),
            project: None,
        };
        let sound = show(&at, "sound-taste").unwrap();
        assert_eq!(sound.scope, Scope::Builtin);
        assert!(sound.body.unwrap().starts_with("# Sound taste"));
        assert!(sound.description.starts_with("Sound taste"));
        for p in ["music", "review"] {
            assert!(sound.parts.contains(&p.to_string()), "{p}");
            assert!(part("sound-taste", p).unwrap().starts_with('#'), "{p}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
