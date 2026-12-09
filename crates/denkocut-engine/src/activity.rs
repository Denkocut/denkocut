// SPDX-License-Identifier: AGPL-3.0-only
//! A revision is a line number of the history (non-empty lines, from 1),
//! so it only grows. Lines at or before `--since` aren't parsed unless the
//! project has versions (format 3), so a long history stays cheap to follow.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::PathBuf;

use clap::Args;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agents::{self, Area};
use crate::commands::{Command, Ctx};
use crate::edit;
use crate::error::{failed, Result};
use crate::model::{Author, AuthorKind, Edit, Event, Operation};
use crate::project::Project;
use crate::versions::{self, Line};

pub const PAGE: usize = 500;

/// What happened in the current version since a revision, oldest first: each proposal and each decision about one (applied, rejected, undone), and new or renamed versions. `result`: `{revision, version, more, events: [{revision, time, author, kind, proposal, summary, area}]}`. Pass `result.revision` as the next --since (0 gives everything); `more` is true when there are more than 500 and the rest come with the next call. `kind` is "proposed", "applied", "rejected", "undone" or "version"; `author` is "human" or "agent:<name>"; `area` is the area of the change (null for markers and versions).
#[derive(Debug, Clone, Args, Deserialize, JsonSchema)]
pub struct ActivityCmd {
    /// Project folder.
    pub project: PathBuf,
    /// The revision already seen: events after it are returned.
    #[arg(long, default_value_t = 0)]
    #[serde(default)]
    pub since: usize,
}

fn author_id(a: &Author) -> String {
    match a.kind {
        AuthorKind::Human if a.name == "you" => "human".into(),
        AuthorKind::Human => format!("human:{}", a.name),
        AuthorKind::Agent => format!("agent:{}", a.name),
        AuthorKind::System => format!("system:{}", a.name),
    }
}

/// Read without parsing the line: serde writes the tag, then the id.
fn proposed_id(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(r#"{"event":"propose","id":""#)?;
    rest.split('"').next()
}

impl Command for ActivityCmd {
    const NAME: &'static str = "activity";
    fn run(self, _ctx: &Ctx) -> Result<Value> {
        let p = Project::open(&self.project)?;
        let text = match std::fs::read_to_string(p.dir.join("history.jsonl")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let mut raw: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        // A torn last line (a crash) isn't counted: the next writer moves it
        // aside and its line number goes to the next event.
        if raw.last().is_some_and(|l| versions::parse_line(l).is_err()) {
            raw.pop();
        }
        let total = raw.len();
        let parse = |i: usize| {
            versions::parse_line(raw[i])
                .map_err(|e| failed(format!("history.jsonl line {} is not valid: {e}", i + 1)))
        };
        let version = p.current_version().to_string();
        let mut parsed: HashMap<usize, Line> = HashMap::new();
        let chain: Vec<usize> = if p.file.format_version >= 3 {
            let lines = (0..total).map(parse).collect::<Result<Vec<Line>>>()?;
            let chain = versions::line_indexes(&lines, &version)?;
            parsed.extend(lines.into_iter().enumerate());
            chain
        } else {
            (0..total).collect()
        };
        let new: Vec<usize> = chain.into_iter().filter(|&i| i >= self.since).collect();
        let more = new.len() > PAGE;
        let page = &new[..new.len().min(PAGE)];
        for &i in page {
            if let Entry::Vacant(slot) = parsed.entry(i) {
                slot.insert(parse(i)?);
            }
        }

        let mut proposals: HashMap<String, Operation> = HashMap::new();
        for line in parsed.values() {
            if let Event::Propose { id, operation, .. } = &line.event {
                proposals.insert(id.clone(), (**operation).clone());
            }
        }
        let missing: Vec<String> = page
            .iter()
            .filter_map(|i| match &parsed[i].event {
                Event::Apply { id, .. } | Event::Reject { id, .. } | Event::Undo { id, .. }
                    if !proposals.contains_key(id) =>
                {
                    Some(id.clone())
                }
                _ => None,
            })
            .collect();
        if !missing.is_empty() {
            for (i, line) in raw.iter().enumerate() {
                if proposed_id(line).is_some_and(|id| missing.iter().any(|m| m == id)) {
                    if let Event::Propose { id, operation, .. } = parse(i)?.event {
                        proposals.insert(id, *operation);
                    }
                }
            }
        }

        let edit: Edit = std::fs::read(p.dir.join("edit.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let track_of = |item: &str| {
            edit.placed
                .iter()
                .find(|x| x.id == item)
                .map(|x| x.track.clone())
                .or_else(|| match proposals.get(item) {
                    Some(Operation::Place { track, .. })
                    | Some(Operation::PlaceGraphic {
                        track, item: None, ..
                    }) => Some(track.clone()),
                    _ => None,
                })
        };
        let describe = |id: &str| -> (String, Option<Area>) {
            match proposals.get(id) {
                Some(op) => (edit::summarize(op).0, agents::area_of(op, &track_of)),
                None => (String::new(), None),
            }
        };

        let events: Vec<Value> = page
            .iter()
            .map(|&i| {
                let (kind, time, author, proposal, summary, area) = match &parsed[&i].event {
                    Event::Propose {
                        id, time, author, ..
                    } => {
                        let (summary, area) = describe(id);
                        ("proposed", time, author, Some(id), summary, area)
                    }
                    Event::Apply { id, time, author }
                    | Event::Reject { id, time, author }
                    | Event::Undo { id, time, author } => {
                        let kind = match &parsed[&i].event {
                            Event::Apply { .. } => "applied",
                            Event::Reject { .. } => "rejected",
                            _ => "undone",
                        };
                        let (summary, area) = describe(id);
                        (kind, time, author, Some(id), summary, area)
                    }
                    Event::Fork {
                        id,
                        time,
                        author,
                        name,
                        from,
                        ..
                    } => {
                        let summary = format!("New version {name} ({id}), a copy of {from}");
                        ("version", time, author, None, summary, None)
                    }
                    Event::NameVersion {
                        id,
                        time,
                        author,
                        name,
                    } => {
                        let summary = format!("Version {id} renamed {name}");
                        ("version", time, author, None, summary, None)
                    }
                };
                json!({
                    "revision": i + 1,
                    "time": time,
                    "author": author_id(author),
                    "kind": kind,
                    "proposal": proposal,
                    "summary": summary,
                    "area": area,
                })
            })
            .collect();
        let revision = match (more, page.last()) {
            (true, Some(&last)) => last + 1,
            _ => total,
        };
        Ok(json!({ "revision": revision, "version": version, "more": more, "events": events }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::commands::run_json;
    use crate::model::{default_targets, MediaItem, MediaKind, SourcePoint, TimeRange};
    use crate::project::{Decision, ProjectFile};

    fn project(name: &str) -> Project {
        let root =
            std::env::temp_dir().join(format!("denkocut-activity-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let p = Project {
            dir: root.join(".denkocut"),
            root,
            file: ProjectFile {
                format_version: 2,
                name: name.into(),
                engine_version: crate::ENGINE_VERSION.into(),
                created: String::new(),
                media: vec![MediaItem {
                    id: "m1".into(),
                    path: "a.mp4".into(),
                    fingerprint: String::new(),
                    kind: MediaKind::Video,
                    starts_left_out: false,
                    info: crate::probe::MediaInfo::default(),
                }],
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        };
        p.save().unwrap();
        p
    }

    fn activity(p: &Project, since: usize) -> Value {
        run_json(
            "activity",
            json!({ "project": p.root, "since": since }),
            &Ctx::new(Author::human(), Arc::new(|_: &str| {})),
        )
        .unwrap()
    }

    fn cut(start: f64) -> Operation {
        Operation::RemoveRanges {
            ranges: vec![TimeRange {
                media_id: "m1".into(),
                start,
                end: start + 1.0,
            }],
            label: "manual".into(),
        }
    }

    fn marker(n: usize) -> Operation {
        Operation::AddMarker {
            at: SourcePoint {
                media_id: "m1".into(),
                time: n as f64,
            },
            label: format!("m{n}"),
        }
    }

    #[test]
    fn activity_gives_each_event_after_a_revision_with_its_author_and_area() {
        let mut p = project("feed");
        assert_eq!(
            activity(&p, 0),
            json!({ "revision": 0, "version": "main", "more": false, "events": [] })
        );
        let claude = Author::agent("claude");
        let id = p.propose(&claude, "tighten", cut(1.0)).unwrap();
        p.decide(&id, Decision::Apply, &Author::human()).unwrap();
        p.propose(&claude, "flag", marker(2)).unwrap();

        let all = activity(&p, 0);
        assert_eq!(all["revision"], 3);
        let rows: Vec<(u64, &str, &str, &str, &str)> = all["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["revision"].as_u64().unwrap(),
                    e["kind"].as_str().unwrap(),
                    e["author"].as_str().unwrap(),
                    e["proposal"].as_str().unwrap(),
                    e["area"].as_str().unwrap_or("-"),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (1, "proposed", "agent:claude", "p1", "cuts"),
                (2, "applied", "human", "p1", "cuts"),
                (3, "proposed", "agent:claude", "p2", "-"),
            ]
        );
        assert_eq!(all["events"][1]["summary"], "Remove 1 section (1.0 s)");

        p.decide(&id, Decision::Undo, &claude).unwrap();
        let later = activity(&p, 3);
        assert_eq!(later["revision"], 4);
        assert_eq!(later["events"].as_array().unwrap().len(), 1);
        assert_eq!(later["events"][0]["kind"], "undone");
        assert_eq!(later["events"][0]["summary"], "Remove 1 section (1.0 s)");
        assert_eq!(later["events"][0]["area"], "cuts");
        assert_eq!(activity(&p, 4)["events"], json!([]));
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn long_histories_come_in_pages_of_500() {
        let p = project("pages");
        let lines: Vec<String> = (1..=1200)
            .map(|n| {
                let ev = Event::Propose {
                    id: format!("p{n}"),
                    time: "2026-11-28T10:00:00Z".into(),
                    author: Author::agent("claude"),
                    reason: String::new(),
                    operation: Box::new(marker(n)),
                };
                versions::line_text(&ev, versions::MAIN).unwrap() + "\n"
            })
            .collect();
        std::fs::write(p.dir.join("history.jsonl"), lines.concat()).unwrap();

        let mut since = 0;
        let mut seen = Vec::new();
        loop {
            let page = activity(&p, since);
            let events = page["events"].as_array().unwrap();
            assert!(events.len() <= PAGE);
            seen.extend(events.iter().map(|e| e["revision"].as_u64().unwrap()));
            since = page["revision"].as_u64().unwrap() as usize;
            if page["more"] == false {
                break;
            }
        }
        assert_eq!(seen, (1..=1200).collect::<Vec<u64>>());
        assert_eq!(since, 1200);
        let _ = std::fs::remove_dir_all(&p.root);
    }

    #[test]
    fn activity_follows_the_current_version_and_skips_a_torn_last_line() {
        let mut p = project("versions");
        let human = Author::human();
        p.propose(&human, "on main", cut(1.0)).unwrap();
        p.fork(&human, "Short", "main").unwrap();
        p.propose(&human, "on alt1", cut(3.0)).unwrap();
        p.switch_version("main").unwrap();
        p.propose(&human, "main again", cut(5.0)).unwrap();

        let main = activity(&p, 0);
        let kinds: Vec<(u64, &str)> = main["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["revision"].as_u64().unwrap(), e["kind"].as_str().unwrap()))
            .collect();
        assert_eq!(main["version"], "main");
        assert_eq!(kinds, [(1, "proposed"), (2, "version"), (4, "proposed")]);
        assert_eq!(main["revision"], 4);

        p.switch_version("alt1").unwrap();
        let alt: Vec<u64> = activity(&p, 0)["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["revision"].as_u64().unwrap())
            .collect();
        assert_eq!(alt, [1, 3]);

        let history = p.dir.join("history.jsonl");
        let mut text = std::fs::read_to_string(&history).unwrap();
        text.push_str("{\"event\":\"prop");
        std::fs::write(&history, text).unwrap();
        assert_eq!(activity(&p, 0)["revision"], 4);
        let _ = std::fs::remove_dir_all(&p.root);
    }
}
