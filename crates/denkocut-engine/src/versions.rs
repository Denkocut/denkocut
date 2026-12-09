// SPDX-License-Identifier: AGPL-3.0-only
//! Every line of `history.jsonl` belongs to a version: its `version` field,
//! or "main" when it has none. A `fork` line starts a version as a copy of
//! another one as it stood at that line. A version's history is its
//! parent's lines up to the fork, then its own.

use serde::{Deserialize, Serialize};

use crate::error::{conflict, not_found, Result};
use crate::model::Event;

pub const MAIN: &str = "main";

#[derive(Debug, Clone)]
pub struct Line {
    pub version: String,
    pub event: Event,
}

#[derive(Deserialize)]
struct Tag {
    #[serde(default)]
    version: Option<String>,
}

pub fn parse_line(text: &str) -> serde_json::Result<Line> {
    let event: Event = serde_json::from_str(text)?;
    let tag: Tag = serde_json::from_str(text)?;
    Ok(Line {
        version: tag.version.unwrap_or_else(|| MAIN.to_string()),
        event,
    })
}

/// Lines of Main have no `version` field, exactly as before versions existed.
pub fn line_text(event: &Event, version: &str) -> serde_json::Result<String> {
    let text = serde_json::to_string(event)?;
    if version == MAIN {
        return Ok(text);
    }
    // The event is a JSON object: add the field before its closing brace.
    let body = text.strip_suffix('}').unwrap_or(&text);
    Ok(format!(
        "{body},\"version\":{}}}",
        serde_json::to_string(version)?
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Version {
    pub id: String,
    pub name: String,
    pub from: Option<String>,
    /// Not counting the proposals it was copied with.
    pub changes: usize,
    pub current: bool,
    #[serde(skip)]
    pub fork_at: usize,
    /// How many lines of its parent's history it copies (format 4's
    /// forks); None copies the parent's lines before the fork line.
    #[serde(skip)]
    pub copies: Option<usize>,
}

pub fn list(lines: &[Line], current: &str) -> Vec<Version> {
    let mut out = vec![Version {
        id: MAIN.into(),
        name: "Main".into(),
        from: None,
        changes: 0,
        current: current == MAIN,
        fork_at: 0,
        copies: None,
    }];
    for (n, line) in lines.iter().enumerate() {
        match &line.event {
            Event::Fork {
                id,
                name,
                from,
                lines: copies,
                ..
            } if !out.iter().any(|v| &v.id == id) => {
                out.push(Version {
                    id: id.clone(),
                    name: name.clone(),
                    from: Some(from.clone()),
                    changes: 0,
                    current: current == id,
                    fork_at: n,
                    copies: *copies,
                });
            }
            Event::NameVersion { id, name, .. } => {
                if let Some(v) = out.iter_mut().find(|v| &v.id == id) {
                    v.name = name.clone();
                }
            }
            Event::Propose { .. } => {
                if let Some(v) = out.iter_mut().find(|v| v.id == line.version) {
                    v.changes += 1;
                }
            }
            _ => {}
        }
    }
    out
}

/// Format 4 adds the computer's tag after a `-` ("p12" and "p12-k3f9qz" are
/// both 12).
pub fn id_number(id: &str, prefix: &str) -> Option<u64> {
    let rest = id.strip_prefix(prefix)?;
    rest.split_once('-').map_or(rest, |(n, _)| n).parse().ok()
}

/// The computer's tag (format 4) keeps ids from several computers from
/// colliding.
pub fn make_id(prefix: &str, n: u64, computer: Option<&str>) -> String {
    match computer {
        Some(tag) => format!("{prefix}{n}-{tag}"),
        None => format!("{prefix}{n}"),
    }
}

/// One past the highest, so ids keep counting up across computers.
pub fn next_id(versions: &[Version], computer: Option<&str>) -> String {
    let highest = versions
        .iter()
        .filter_map(|v| id_number(&v.id, "alt"))
        .max()
        .unwrap_or(0);
    make_id("alt", highest + 1, computer)
}

pub fn find<'a>(versions: &'a [Version], id: &str) -> Result<&'a Version> {
    versions.iter().find(|v| v.id == id).ok_or_else(|| {
        let ids: Vec<&str> = versions.iter().map(|v| v.id.as_str()).collect();
        not_found(format!(
            "there's no version {id}. Versions: {}",
            ids.join(", ")
        ))
    })
}

fn indexes(lines: &[Line], versions: &[Version], id: &str, depth: usize) -> Result<Vec<usize>> {
    if depth > versions.len() {
        return Err(conflict(
            "history.jsonl has versions copied from each other in a loop",
        ));
    }
    let v = find(versions, id)?;
    let mut out: Vec<usize> = match &v.from {
        Some(parent) => {
            let theirs = indexes(lines, versions, parent, depth + 1)?.into_iter();
            match v.copies {
                Some(count) => theirs.take(count).collect(),
                None => theirs.filter(|&n| n < v.fork_at).collect(),
            }
        }
        None => Vec::new(),
    };
    out.extend((v.fork_at..lines.len()).filter(|&n| lines[n].version == v.id));
    Ok(out)
}

pub fn line_indexes(lines: &[Line], version: &str) -> Result<Vec<usize>> {
    indexes(lines, &list(lines, version), version, 0)
}

pub fn events(lines: &[Line], version: &str) -> Result<Vec<Event>> {
    let versions = list(lines, version);
    Ok(indexes(lines, &versions, version, 0)?
        .into_iter()
        .map(|n| lines[n].event.clone())
        .filter(|e| !matches!(e, Event::Fork { .. } | Event::NameVersion { .. }))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Author, Operation};

    fn line(version: &str, event: Event) -> Line {
        Line {
            version: version.into(),
            event,
        }
    }
    fn propose(id: &str) -> Event {
        Event::Propose {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
            reason: String::new(),
            operation: Box::new(Operation::SetClipOrder { order: vec![] }),
        }
    }
    fn apply(id: &str) -> Event {
        Event::Apply {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
        }
    }
    fn fork(id: &str, from: &str) -> Event {
        Event::Fork {
            id: id.into(),
            time: String::new(),
            author: Author::human(),
            name: format!("Try {id}"),
            from: from.into(),
            lines: None,
        }
    }
    /// A format 4 fork.
    fn copy(id: &str, from: &str, lines: usize) -> Line {
        line(
            id,
            Event::Fork {
                id: id.into(),
                time: String::new(),
                author: Author::human(),
                name: format!("Try {id}"),
                from: from.into(),
                lines: Some(lines),
            },
        )
    }
    fn ids(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .map(|e| match e {
                Event::Apply { id, .. } => format!("apply {id}"),
                e => e.id().to_string(),
            })
            .collect()
    }

    /// p1 on Main; alt1 copies Main; p2 on alt1, p3 on Main after the
    /// fork; alt2 copies alt1.
    fn history() -> Vec<Line> {
        vec![
            line(MAIN, propose("p1")),
            line(MAIN, apply("p1")),
            line(MAIN, fork("alt1", MAIN)),
            line("alt1", propose("p2")),
            line(MAIN, propose("p3")),
            line("alt1", apply("p2")),
            line(MAIN, fork("alt2", "alt1")),
            line("alt2", apply("p1")),
        ]
    }

    #[test]
    fn a_version_replays_its_parent_up_to_the_fork_then_its_own_lines() {
        let lines = history();
        assert_eq!(
            ids(&events(&lines, MAIN).unwrap()),
            ["p1", "apply p1", "p3"]
        );
        assert_eq!(
            ids(&events(&lines, "alt1").unwrap()),
            ["p1", "apply p1", "p2", "apply p2"]
        );
        assert_eq!(
            ids(&events(&lines, "alt2").unwrap()),
            ["p1", "apply p1", "p2", "apply p2", "apply p1"]
        );
        assert!(events(&lines, "alt9").is_err());
    }

    #[test]
    fn a_counted_fork_reads_the_same_whatever_order_the_versions_are_in() {
        // This computer: p1 and p2 on Main, alt1 copies those 2 lines, p3 on
        // alt1, then p4 on Main.
        let here = vec![
            line(MAIN, propose("p1")),
            line(MAIN, propose("p2")),
            copy("alt1", MAIN, 2),
            line("alt1", propose("p3")),
            line(MAIN, propose("p4")),
        ];
        // Another computer got Main's p4 before it heard of alt1.
        let there = vec![
            line(MAIN, propose("p1")),
            line(MAIN, propose("p2")),
            line(MAIN, propose("p4")),
            copy("alt1", MAIN, 2),
            line("alt1", propose("p3")),
        ];
        for lines in [&here, &there] {
            assert_eq!(ids(&events(lines, "alt1").unwrap()), ["p1", "p2", "p3"]);
            assert_eq!(ids(&events(lines, MAIN).unwrap()), ["p1", "p2", "p4"]);
            let list = list(lines, MAIN);
            assert_eq!(list[1].changes, 1, "alt1 made p3");
            assert_eq!(list[0].changes, 3, "Main made p1, p2 and p4");
        }
    }

    #[test]
    fn the_list_counts_each_versions_own_changes() {
        let lines = history();
        let list = list(&lines, "alt1");
        let row: Vec<(&str, Option<&str>, usize, bool)> = list
            .iter()
            .map(|v| (v.id.as_str(), v.from.as_deref(), v.changes, v.current))
            .collect();
        assert_eq!(
            row,
            [
                ("main", None, 2, false),
                ("alt1", Some("main"), 1, true),
                ("alt2", Some("alt1"), 0, false)
            ]
        );
        assert_eq!(next_id(&list, None), "alt3");
        assert_eq!(next_id(&list, Some("k3f9qz")), "alt3-k3f9qz");
    }

    #[test]
    fn main_lines_are_written_as_before_and_others_carry_their_version() {
        let main = line_text(&apply("p1"), MAIN).unwrap();
        assert!(!main.contains("version"), "{main}");
        let other = line_text(&apply("p1"), "alt1").unwrap();
        assert!(other.ends_with(",\"version\":\"alt1\"}"), "{other}");
        assert_eq!(parse_line(&other).unwrap().version, "alt1");
        assert_eq!(parse_line(&main).unwrap().version, MAIN);
        // A line from before versions existed is Main.
        let old =
            r#"{"event":"apply","id":"p1","time":"t","author":{"kind":"human","name":"you"}}"#;
        assert_eq!(parse_line(old).unwrap().version, MAIN);
    }
}
