//! Files are written to a temporary name beside them and renamed, so a
//! crash never leaves a half-written file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::edit;
use crate::error::{conflict, failed, invalid, not_found, Result};
use crate::model::{
    default_targets, Author, Edit, Event, MediaItem, MediaKind, Operation, ProposalStatus,
    ProposalView, Target, Transcript,
};
use crate::probe;
use crate::tools::Tools;
use crate::util::{now, write_atomic, write_json};
use crate::versions;
use crate::waveform::Peaks;
use crate::ENGINE_VERSION;

pub const PROJECT_DIR: &str = ".denkocut";
/// The newest project format this engine reads. Format 3 is a history with
/// versions: an older engine would mix their lines into Main. Format 4 is a
/// history several computers add to (sync): new ids carry the tag of
/// the computer that made them, which an older engine would number over.
pub const FORMAT_VERSION: u32 = 4;
/// The format whose new ids carry this computer's tag.
const SHARED_FORMAT: u32 = 4;
/// New projects start at format 1. They move to format 2 only when the first
/// change an older engine can't read (tracks, placed clips) is recorded, so
/// projects that don't use those stay readable by older engines.
const FIRST_FORMAT: u32 = 1;

const VIDEO_EXT: [&str; 9] = [
    "mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "m2ts", "wmv",
];
const AUDIO_EXT: [&str; 7] = ["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus"];
const IMAGE_EXT: [&str; 5] = ["png", "jpg", "jpeg", "webp", "heic"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub format_version: u32,
    pub name: String,
    pub engine_version: String,
    pub created: String,
    pub media: Vec<MediaItem>,
    pub targets: Vec<Target>,
    /// The version of the edit every command works on (none is Main).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
    /// The sound crossfade at every cut, in frames, until the edit sets
    /// one. New projects get 2; projects made before crossfades have none,
    /// so they keep rendering as they did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_crossfade_frames: Option<u32>,
    /// Whether DenkoCut sends stills from this video to agents' AI services
    /// (`shots`). On unless a person turned it off, so only `false`
    /// is written.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub agents_see_stills: bool,
}

fn on() -> bool {
    true
}

fn is_on(value: &bool) -> bool {
    *value
}

pub const NEW_PROJECT_CROSSFADE_FRAMES: u32 = 2;

/// How long a change waits for others to finish being written before giving
/// up. One write takes milliseconds, but many agents writing at once on a
/// busy computer queue up, so only a stuck process gets here.
#[cfg(not(test))]
const LOCK_WAIT: Duration = Duration::from_secs(30);
// Long enough that eight test writers queued on a busy machine never give up;
// only the test that waits on purpose pays it.
#[cfg(test)]
const LOCK_WAIT: Duration = Duration::from_secs(5);

thread_local! {
    /// The project folders whose history lock this thread holds, and how
    /// many times, so a command holding it can still `propose` and `decide`.
    static HELD: RefCell<HashMap<PathBuf, usize>> = RefCell::new(HashMap::new());
}

/// The history lock of one project while it's held; dropping it releases
/// it. Only the outermost guard on a thread holds the file.
#[derive(Debug)]
pub struct HistoryLock {
    dir: PathBuf,
    /// The locked file (outermost guard only); dropped after `drop` runs.
    _file: Option<fs::File>,
    /// Whether this guard was counted in `HELD` (false when `edit_lock`
    /// found no project and holds nothing).
    counted: bool,
}

impl Drop for HistoryLock {
    fn drop(&mut self) {
        if !self.counted {
            return;
        }
        HELD.with(|h| {
            let mut held = h.borrow_mut();
            if let Some(n) = held.get_mut(&self.dir) {
                *n -= 1;
                if *n == 0 {
                    held.remove(&self.dir);
                }
            }
        });
    }
}

fn lock_history(dir: &Path) -> Result<HistoryLock> {
    let dir = dir.to_path_buf();
    let nested = HELD.with(|h| match h.borrow_mut().get_mut(&dir) {
        Some(n) => {
            *n += 1;
            true
        }
        None => false,
    });
    if nested {
        return Ok(HistoryLock {
            dir,
            _file: None,
            counted: true,
        });
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("history.lock"))?;
    let file = match file.try_lock() {
        Ok(()) => file,
        Err(fs::TryLockError::WouldBlock) => wait_for_lock(file)?,
        Err(fs::TryLockError::Error(e)) => return Err(e.into()),
    };
    HELD.with(|h| h.borrow_mut().insert(dir.clone(), 1));
    Ok(HistoryLock {
        dir,
        _file: Some(file),
        counted: true,
    })
}

/// Waits for the lock in the operating system's queue, so writers take turns
/// in the order they asked. (Trying again every few milliseconds let one
/// process lose every race on a busy computer and give up.) Gives up after
/// `LOCK_WAIT`; the lock taken after that is let go at once.
fn wait_for_lock(file: fs::File) -> Result<fs::File> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let locked = file.lock().map(|()| file);
        // Nobody waits any more: dropping the file here releases the lock.
        let _ = tx.send(locked);
    });
    match rx.recv_timeout(LOCK_WAIT) {
        Ok(locked) => Ok(locked?),
        Err(_) => Err(conflict(
            "another change to this project is still being written; try again in a moment",
        )),
    }
}

/// This computer's tag: six lowercase letters and digits, made once and
/// kept in `computer.json` in DenkoCut's settings folder. Not a secret and
/// not tied to the person: it only keeps ids from two computers apart.
pub fn computer_tag() -> Result<String> {
    let path = crate::brand::config_dir()?.join("computer.json");
    let valid = |t: &str| {
        t.len() == 6
            && t.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    if let Ok(text) = fs::read_to_string(&path) {
        let saved: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(tag) = saved["tag"].as_str().filter(|t| valid(t)) {
            return Ok(tag.to_string());
        }
    }
    let tag = crate::util::random_id(6);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_json(&path, &serde_json::json!({ "tag": tag }))?;
    Ok(tag)
}

/// `index/speech-<id>.json`: what the speech check heard in a clip.
#[derive(Serialize, Deserialize)]
struct Speech {
    seconds: f64,
}

#[derive(Debug, Clone)]
pub struct Project {
    /// The folder of clips.
    pub root: PathBuf,
    /// `<root>/.denkocut`.
    pub dir: PathBuf,
    pub file: ProjectFile,
}

#[derive(Debug, Clone, Serialize)]
pub struct InitOutcome {
    pub created: bool,
    #[serde(flatten)]
    pub media: AddOutcome,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AddOutcome {
    pub added: Vec<String>,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Apply,
    Reject,
    Undo,
}

impl Project {
    /// The project folder for a path that is either the clips folder or the
    /// `.denkocut` folder itself.
    pub fn locate_dir(path: &Path) -> PathBuf {
        let is_project_dir = path.file_name().map(|n| n == PROJECT_DIR).unwrap_or(false);
        if is_project_dir || path.join("project.json").is_file() {
            path.to_path_buf()
        } else {
            path.join(PROJECT_DIR)
        }
    }

    pub fn exists(path: &Path) -> bool {
        Self::locate_dir(path).join("project.json").is_file()
    }

    pub fn open(path: &Path) -> Result<Self> {
        // Always work with absolute paths: FFmpeg runs from inside renders/.
        let path = resolve(path);
        let path = path.as_path();
        let dir = Self::locate_dir(path);
        let file_path = dir.join("project.json");
        if !file_path.is_file() {
            return Err(not_found(format!(
                "no DenkoCut project at {}. Create one with `denkocut init <folder>`.",
                path.display()
            )));
        }
        let file: ProjectFile = serde_json::from_slice(&fs::read(&file_path)?)?;
        if file.format_version > FORMAT_VERSION {
            return Err(conflict(format!(
                "this project uses format version {}, but this engine only understands up to {}. Update DenkoCut.",
                file.format_version, FORMAT_VERSION
            )));
        }
        check_names(&file)?;
        let root = dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dir.clone());
        Ok(Self { root, dir, file })
    }

    /// The folder is created if it doesn't exist yet. With `fresh`, the
    /// folder must be new or empty: it starts an empty project. With
    /// `leave_out`, the new videos start out of the main video.
    pub fn init(
        tools: &Tools,
        folder: &Path,
        fresh: bool,
        leave_out: bool,
        progress: &dyn Fn(&str),
    ) -> Result<(Self, InitOutcome)> {
        if fresh {
            require_empty(folder)?;
        }
        if folder.exists() && !folder.is_dir() {
            return Err(invalid(format!("{} is not a folder", folder.display())));
        }
        fs::create_dir_all(folder)?;
        let root = resolve(folder);
        let created = !Self::exists(&root);
        let mut project = if created {
            let dir = root.join(PROJECT_DIR);
            Self {
                root: root.clone(),
                dir,
                file: ProjectFile {
                    format_version: FIRST_FORMAT,
                    name: folder_name(&root),
                    engine_version: ENGINE_VERSION.into(),
                    created: now(),
                    media: Vec::new(),
                    targets: default_targets(),
                    current_version: None,
                    default_crossfade_frames: Some(NEW_PROJECT_CROSSFADE_FRAMES),
                    agents_see_stills: true,
                },
            }
        } else {
            Self::open(&root)?
        };
        for sub in ["index", "cache", "renders"] {
            fs::create_dir_all(project.dir.join(sub))?;
        }
        let media = project.add_media(tools, &[root], leave_out, progress)?;
        if !project.history_path().exists() {
            fs::write(project.history_path(), "")?;
        }
        Ok((project, InitOutcome { created, media }))
    }

    /// Clips keep pointing at the original footage. Previews, renders and
    /// exports are not copied.
    pub fn save_copy(&self, to: &Path) -> Result<Self> {
        Self::check_copy_target(to)?;
        fs::create_dir_all(to)?;
        let root = resolve(to);
        let mut file = self.file.clone();
        file.name = folder_name(&root);
        for item in &mut file.media {
            item.path = stored_path(&root, &resolve(&self.media_path(item)));
        }
        let copy = Self {
            dir: root.join(PROJECT_DIR),
            root,
            file,
        };
        copy.save()?;
        for name in ["history.jsonl", "edit.json", "agents.json", "notes.md"] {
            let from = self.dir.join(name);
            if from.is_file() {
                fs::copy(&from, copy.dir.join(name))?;
            }
        }
        copy_dir(&self.dir.join("index"), &copy.dir.join("index"))?;
        if self.dir.join("conversations").is_dir() {
            copy_dir(
                &self.dir.join("conversations"),
                &copy.dir.join("conversations"),
            )?;
        }
        for sub in ["cache", "renders"] {
            fs::create_dir_all(copy.dir.join(sub))?;
        }
        Ok(copy)
    }

    pub fn check_copy_target(to: &Path) -> Result<()> {
        require_empty(to)
    }

    /// Files are referenced where they are, never copied. A folder adds the
    /// media files directly inside it. Files already in the project are left
    /// as they are. With `leave_out`, new videos start out of the main video.
    pub fn add_media(
        &mut self,
        tools: &Tools,
        paths: &[PathBuf],
        leave_out: bool,
        progress: &dyn Fn(&str),
    ) -> Result<AddOutcome> {
        let (todo, skipped) = self.plan_add(paths)?;
        let mut outcome = AddOutcome {
            added: Vec::new(),
            skipped,
        };
        let mut found: Vec<MediaItem> = Vec::new();
        for (file, stored, kind) in todo {
            progress(&format!("Analyzing {stored} ..."));
            let info = match probe::probe(tools, &file) {
                Ok(info) => info,
                Err(e) => {
                    outcome.skipped.push(format!("{stored}: {e}"));
                    continue;
                }
            };
            let kind = if info.is_still_image {
                MediaKind::Image
            } else if kind == MediaKind::Video && !info.has_video {
                MediaKind::Audio
            } else {
                kind
            };
            found.push(MediaItem {
                id: String::new(),
                path: stored,
                fingerprint: fingerprint(&file)?,
                kind,
                info,
                // Only videos are ever in the main video.
                starts_left_out: leave_out && kind == MediaKind::Video,
            });
        }
        // Ids are given out under the lock, against project.json as it is
        // now, so two adds at once can't hand out the same id.
        let _lock = self.lock()?;
        self.reload_file()?;
        // One past the highest, with this computer's tag in format 4, so
        // files added on two computers never get the same id.
        let tag = self.computer_tag()?;
        for mut item in found {
            if self.file.media.iter().any(|m| m.path == item.path) {
                continue;
            }
            let highest = self
                .file
                .media
                .iter()
                .filter_map(|m| versions::id_number(&m.id, "m"))
                .max()
                .unwrap_or(0);
            item.id = versions::make_id("m", highest + 1, tag.as_deref());
            outcome.added.push(item.id.clone());
            self.file.media.push(item);
        }
        self.save()?;
        self.write_edit_cache()?;
        Ok(outcome)
    }

    /// What adding `paths` would do, without reading any file's format or
    /// changing anything: the new media files as the project would record
    /// them, and the files left out with the reason.
    pub fn would_add(&self, paths: &[PathBuf]) -> Result<(Vec<String>, Vec<String>)> {
        let (todo, skipped) = self.plan_add(paths)?;
        Ok((
            todo.into_iter().map(|(_, stored, _)| stored).collect(),
            skipped,
        ))
    }

    /// The new media files among `paths` (each resolved, as it would be
    /// stored, and its kind from its extension), and the files left out with
    /// the reason.
    #[allow(clippy::type_complexity)]
    fn plan_add(
        &self,
        paths: &[PathBuf],
    ) -> Result<(Vec<(PathBuf, String, MediaKind)>, Vec<String>)> {
        let in_project: Vec<PathBuf> = self
            .file
            .media
            .iter()
            .map(|m| resolve(&self.media_path(m)))
            .collect();
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut todo = Vec::new();
        let mut skipped = Vec::new();
        for (file, named) in expand(paths)? {
            if !file.is_file() {
                skipped.push(format!("{}: file not found", file.display()));
                continue;
            }
            let file = resolve(&file);
            if seen.contains(&file) {
                continue;
            }
            seen.push(file.clone());
            let stored = stored_path(&self.root, &file);
            if in_project.contains(&file) {
                if named {
                    skipped.push(format!("{stored}: already in the project"));
                }
                continue;
            }
            let Some(kind) = media_kind_for(&file) else {
                skipped.push(format!("{stored}: not a video, audio or image file"));
                continue;
            };
            todo.push((file, stored, kind));
        }
        Ok((todo, skipped))
    }

    /// Pick up project.json as another process may have left it.
    pub(crate) fn reload_file(&mut self) -> Result<()> {
        let path = self.dir.join("project.json");
        if path.is_file() {
            self.file = serde_json::from_slice(&fs::read(path)?)?;
            check_names(&self.file)?;
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        write_json(&self.dir.join("project.json"), &self.file)
    }

    pub fn media(&self, id: &str) -> Result<&MediaItem> {
        // Only graphics (graphics.rs) have no media.
        if id.is_empty() {
            return Err(invalid(
                "a graphic has no media file: change it with `graphic --item <id>` (layout, text, length, blend, place), move it with `place --move`, or take it off with `unplace`",
            ));
        }
        self.file
            .media
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| not_found(format!("no clip with id '{id}' in this project")))
    }

    pub fn media_path(&self, item: &MediaItem) -> PathBuf {
        let p = PathBuf::from(&item.path);
        if p.is_absolute() {
            p
        } else {
            self.root.join(p)
        }
    }

    pub fn target(&self, name: &str) -> Result<&Target> {
        let wanted = name.replace([':', '/'], "x");
        self.file
            .targets
            .iter()
            .find(|t| t.name == wanted)
            .ok_or_else(|| {
                let names: Vec<&str> = self.file.targets.iter().map(|t| t.name.as_str()).collect();
                invalid(format!(
                    "unknown target '{name}'. Available: {}",
                    names.join(", ")
                ))
            })
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
    }

    fn history_path(&self) -> PathBuf {
        self.dir.join("history.jsonl")
    }

    pub fn events(&self) -> Result<Vec<Event>> {
        Ok(self.events_checked()?.0)
    }

    pub fn current_version(&self) -> &str {
        self.file
            .current_version
            .as_deref()
            .unwrap_or(versions::MAIN)
    }

    pub fn events_checked(&self) -> Result<(Vec<Event>, Option<String>)> {
        let (lines, warning) = self.lines_checked()?;
        Ok((versions::events(&lines, self.current_version())?, warning))
    }

    pub fn versions(&self) -> Result<Vec<versions::Version>> {
        Ok(versions::list(
            &self.lines_checked()?.0,
            self.current_version(),
        ))
    }

    /// The history moves to format 3.
    pub fn fork(&mut self, author: &Author, name: &str, from: &str) -> Result<String> {
        let _lock = self.lock()?;
        self.reload_file()?;
        let lines = self.lines_checked()?.0;
        let list = versions::list(&lines, self.current_version());
        versions::find(&list, from)?;
        // Its whole chain must be readable before anything is written.
        versions::events(&lines, from)?;
        let id = versions::next_id(&list, self.computer_tag()?.as_deref());
        // Format 3 first, so an older engine refuses the project before it
        // could meet a line it can't read.
        if self.file.format_version < 3 {
            self.file.format_version = 3;
            self.save()?;
        }
        // Format 4: it copies a count of lines and is a line of the new
        // version, so the parent's lines read the same on every computer.
        let shared = self.shared_across_computers();
        let copies = if shared {
            Some(versions::line_indexes(&lines, from)?.len())
        } else {
            None
        };
        let fork = Event::Fork {
            id: id.clone(),
            time: now(),
            author: author.clone(),
            name: name.to_string(),
            from: from.to_string(),
            lines: copies,
        };
        if shared {
            self.append_to(&fork, &id)?;
        } else {
            self.append(&fork)?;
        }
        self.file.current_version = Some(id.clone());
        self.save()?;
        self.write_edit_cache()?;
        Ok(id)
    }

    /// This computer's tag, for new ids in a project several computers add
    /// to (format 4); None in older formats.
    fn computer_tag(&self) -> Result<Option<String>> {
        if self.file.format_version < SHARED_FORMAT {
            return Ok(None);
        }
        computer_tag().map(Some)
    }

    /// Let several computers add to this project's history from now on
    /// (sync): it moves to format 4, so new ids carry the computer's
    /// tag and an older engine refuses the project. There's no way back,
    /// since ids written meanwhile keep their tags. Returns this computer's tag.
    pub fn share_across_computers(&mut self) -> Result<String> {
        let _lock = self.lock()?;
        self.reload_file()?;
        let tag = computer_tag()?;
        if self.file.format_version < SHARED_FORMAT {
            self.file.format_version = SHARED_FORMAT;
            self.save()?;
        }
        Ok(tag)
    }

    pub fn shared_across_computers(&self) -> bool {
        self.file.format_version >= SHARED_FORMAT
    }

    /// Only a person calls this; `shots` checks.
    pub fn set_agents_see_stills(&mut self, allow: bool) -> Result<()> {
        let _lock = self.lock()?;
        self.reload_file()?;
        self.file.agents_see_stills = allow;
        self.save()
    }

    /// Nothing in the history changes.
    pub fn switch_version(&mut self, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        self.reload_file()?;
        let list = versions::list(&self.lines_checked()?.0, self.current_version());
        versions::find(&list, id)?;
        self.file.current_version = (id != versions::MAIN).then(|| id.to_string());
        self.save()?;
        self.write_edit_cache()
    }

    pub fn rename_version(&mut self, author: &Author, id: &str, name: &str) -> Result<()> {
        let _lock = self.lock()?;
        let list = versions::list(&self.lines_checked()?.0, self.current_version());
        versions::find(&list, id)?;
        if self.file.format_version < 3 {
            self.reload_file()?;
            self.file.format_version = 3;
            self.save()?;
        }
        self.append(&Event::NameVersion {
            id: id.to_string(),
            time: now(),
            author: author.clone(),
            name: name.to_string(),
        })
    }

    /// Every line of the history with its version, plus a warning when the
    /// last line is broken (a write cut short by a crash). That line is
    /// skipped, and set aside in `history.broken` by the next change, so
    /// the project still opens. A broken line anywhere else is an error.
    pub fn lines_checked(&self) -> Result<(Vec<versions::Line>, Option<String>)> {
        let path = self.history_path();
        if !path.exists() {
            return Ok((Vec::new(), None));
        }
        let text = fs::read_to_string(path)?;
        let lines: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .collect();
        let mut events = Vec::new();
        for (i, (n, line)) in lines.iter().enumerate() {
            match versions::parse_line(line) {
                Ok(ev) => events.push(ev),
                Err(_) if i + 1 == lines.len() => {
                    let warning = format!(
                        "The last line of history.jsonl (line {}) is incomplete, probably from a crash while it was written. It is ignored, and set aside in history.broken with the next change.",
                        n + 1
                    );
                    return Ok((events, Some(warning)));
                }
                Err(e) => {
                    return Err(failed(format!(
                        "history.jsonl line {} is not valid: {e}",
                        n + 1
                    )))
                }
            }
        }
        Ok((events, None))
    }

    /// An exclusive lock on the project's history, held from reading the
    /// history to deciding what to write until the write is done, so changes
    /// from several processes (the desktop app, agents, scripts) never
    /// interleave. It's released when the returned guard is dropped.
    fn lock(&self) -> Result<HistoryLock> {
        fs::create_dir_all(&self.dir)?;
        lock_history(&self.dir)
    }

    /// The same lock, for other files of the project that several
    /// processes write (the B-roll moments).
    pub(crate) fn write_lock(&self) -> Result<HistoryLock> {
        self.lock()
    }

    /// The history lock for a command that works out a change from the
    /// current edit and then records it: taken before the project is read,
    /// so nothing another process writes in between can make the change
    /// stale. `propose` and `decide` inside it don't wait for it again.
    /// Without a project at `path` it holds nothing, and opening the
    /// project reports why.
    pub fn edit_lock(path: &Path) -> Result<HistoryLock> {
        let dir = Self::locate_dir(&resolve(path));
        if !dir.join("project.json").is_file() {
            return Ok(HistoryLock {
                dir,
                _file: None,
                counted: false,
            });
        }
        lock_history(&dir)
    }

    /// Add one event to the history as one write of a whole line. Call with
    /// the lock held.
    fn append(&self, ev: &Event) -> Result<()> {
        self.append_to(ev, self.current_version())
    }

    /// Append an event as a line of `version`. In a synced project, refused
    /// with `locked` while someone else is editing that version.
    fn append_to(&self, ev: &Event, version: &str) -> Result<()> {
        if self.shared_across_computers() {
            if let Some(hold) = crate::sync::held_elsewhere(&self.dir, version)? {
                let name = if version == versions::MAIN {
                    "Main".to_string()
                } else {
                    format!("version {version}")
                };
                return Err(crate::sync::held_error(&hold, &name));
            }
        }
        let mut line = String::new();
        if self.set_aside_broken_last_line()? {
            line.push('\n');
        }
        line.push_str(&versions::line_text(ev, version)?);
        line.push('\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.history_path())?
            .write_all(line.as_bytes())?;
        Ok(())
    }

    /// Move an unreadable last line (a write cut short) out of the history
    /// into `history.broken`, so the next event doesn't run into it. Returns
    /// whether the history then needs a newline before the next event.
    fn set_aside_broken_last_line(&self) -> Result<bool> {
        let path = self.history_path();
        if !path.is_file() {
            return Ok(false);
        }
        let text = fs::read_to_string(&path)?;
        let body = text.trim_end();
        let start = body.rfind('\n').map_or(0, |i| i + 1);
        let last = &body[start..];
        if last.trim().is_empty() || versions::parse_line(last).is_ok() {
            return Ok(!text.is_empty() && !text.ends_with('\n'));
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("history.broken"))?
            .write_all(format!("{last}\n").as_bytes())?;
        OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_len(start as u64)?;
        Ok(false)
    }

    pub fn edit(&self) -> Result<Edit> {
        Ok(edit::materialize(&self.file.media, &self.events()?).0)
    }

    /// Call with the lock held.
    pub(crate) fn write_edit_cache(&self) -> Result<()> {
        write_json(&self.dir.join("edit.json"), &self.edit()?)
    }

    pub fn proposals(&self) -> Result<Vec<ProposalView>> {
        Ok(edit::materialize(&self.file.media, &self.events()?).1)
    }

    pub fn proposal(&self, id: &str) -> Result<ProposalView> {
        self.proposals()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| not_found(format!("no proposal with id '{id}'")))
    }

    pub fn propose(
        &mut self,
        author: &Author,
        reason: &str,
        operation: Operation,
    ) -> Result<String> {
        let _lock = self.lock()?;
        crate::agents::check_proposal(self, author, &operation)?;
        // Ids are unique across every version: one past the highest, and in
        // format 4 tagged with this computer.
        let highest = self
            .lines_checked()?
            .0
            .iter()
            .filter_map(|l| match &l.event {
                Event::Propose { id, .. } => versions::id_number(id, "p"),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let id = versions::make_id("p", highest + 1, self.computer_tag()?.as_deref());
        if operation.needs_format_2() && self.file.format_version < 2 {
            // The proposal stays in the version this command works on, even
            // if another process switched versions meanwhile.
            let version = self.file.current_version.clone();
            self.reload_file()?;
            self.file.format_version = self.file.format_version.max(2);
            self.save()?;
            self.file.current_version = version;
        }
        self.append(&Event::Propose {
            id: id.clone(),
            time: now(),
            author: author.clone(),
            reason: reason.to_string(),
            operation: Box::new(operation),
        })?;
        self.write_edit_cache()?;
        Ok(id)
    }

    /// Record a decision about a proposal, checking it makes sense first:
    /// applying or undoing a change to a locked track is refused.
    pub fn decide(&self, id: &str, decision: Decision, author: &Author) -> Result<()> {
        let _lock = self.lock()?;
        let events = self.events()?;
        let (edit, proposals) = edit::materialize(&self.file.media, &events);
        let proposal = proposals
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| not_found(format!("no proposal with id '{id}'")))?;
        let current = proposal.status;
        let allowed = match decision {
            Decision::Apply => current != ProposalStatus::Applied,
            Decision::Reject => current == ProposalStatus::Proposed,
            Decision::Undo => current == ProposalStatus::Applied,
        };
        let verb = match decision {
            Decision::Apply => "apply",
            Decision::Reject => "reject",
            Decision::Undo => "undo",
        };
        if !allowed {
            let status = serde_json::to_value(current)?
                .as_str()
                .unwrap_or("?")
                .to_string();
            return Err(conflict(format!("can't {verb} {id}: it is {status}")));
        }
        crate::agents::check_decision(self, author, verb, id, &proposal.operation, &edit)?;
        if decision != Decision::Reject {
            edit::check_unlocked(&edit, &proposal.operation)?;
        }
        // Only a first apply: a redo puts back what was there before.
        let first_apply = matches!(current, ProposalStatus::Proposed | ProposalStatus::Rejected);
        if decision == Decision::Apply && first_apply {
            if let Some(why) = edit::stale_reason(&events, id) {
                return Err(conflict(why));
            }
        }
        let (time, author) = (now(), author.clone());
        let id = id.to_string();
        let ev = match decision {
            Decision::Apply => Event::Apply { id, time, author },
            Decision::Reject => Event::Reject { id, time, author },
            Decision::Undo => Event::Undo { id, time, author },
        };
        self.append(&ev)?;
        self.write_edit_cache()?;
        Ok(())
    }

    fn transcript_path(&self, media_id: &str) -> PathBuf {
        self.dir
            .join("index")
            .join(format!("transcript-{media_id}.json"))
    }

    /// A clip's transcript, with the words the person spelled another way
    /// (`word-text`). Reads the history for them: in a loop, use
    /// `transcript_with` and the edit at hand.
    pub fn transcript(&self, media_id: &str) -> Result<Option<Transcript>> {
        self.transcript_with(&self.edit()?, media_id)
    }

    pub fn transcript_with(&self, edit: &Edit, media_id: &str) -> Result<Option<Transcript>> {
        let mut transcript = self.heard(media_id)?;
        if let Some(t) = &mut transcript {
            edit::spell_words(edit, media_id, &mut t.words);
        }
        Ok(transcript)
    }

    /// A clip's transcript as it was heard, as saved: to change and save it.
    pub fn heard(&self, media_id: &str) -> Result<Option<Transcript>> {
        let path = self.transcript_path(media_id);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
    }

    pub fn save_transcript(&self, transcript: &Transcript) -> Result<()> {
        fs::create_dir_all(self.dir.join("index"))?;
        write_json(&self.transcript_path(&transcript.media_id), transcript)
    }

    /// `v2` goes up when the way pauses are measured changes.
    fn silences_path(&self, media_id: &str) -> PathBuf {
        self.dir
            .join("index")
            .join(format!("pauses-{media_id}-v2.json"))
    }

    pub fn silences(&self, media_id: &str) -> Result<Option<Vec<(f64, f64)>>> {
        let path = self.silences_path(media_id);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
    }

    pub fn save_silences(&self, media_id: &str, silences: &[(f64, f64)]) -> Result<()> {
        fs::create_dir_all(self.dir.join("index"))?;
        write_json(&self.silences_path(media_id), &silences)
    }

    fn speech_path(&self, media_id: &str) -> PathBuf {
        self.dir
            .join("index")
            .join(format!("speech-{media_id}.json"))
    }

    pub fn speech(&self, media_id: &str) -> Result<Option<f64>> {
        let path = self.speech_path(media_id);
        if !path.exists() {
            return Ok(None);
        }
        let heard: Speech = serde_json::from_slice(&fs::read(path)?)?;
        Ok(Some(heard.seconds))
    }

    pub fn save_speech(&self, media_id: &str, seconds: f64) -> Result<()> {
        fs::create_dir_all(self.dir.join("index"))?;
        write_json(&self.speech_path(media_id), &Speech { seconds })
    }

    fn transcribing_path(&self, media_id: &str) -> PathBuf {
        self.dir
            .join("cache")
            .join(format!("transcribing-{media_id}.lock"))
    }

    /// Hold the clip's transcribing lock until the returned file is dropped,
    /// so two transcriptions of one clip (the app's background pass, an
    /// agent, the person) never run side by side. If another process holds
    /// it, `waiting` is called and this waits for it to finish: there's no
    /// deadline, as transcribing a long clip takes minutes, and the system
    /// lets go of a lock when its process ends, even in a crash.
    pub fn lock_transcribing(&self, media_id: &str, waiting: impl FnOnce()) -> Result<fs::File> {
        fs::create_dir_all(self.dir.join("cache"))?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.transcribing_path(media_id))?;
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) => waiting(),
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
        file.lock()?;
        Ok(file)
    }

    pub fn transcribing(&self, media_id: &str) -> bool {
        fs::File::open(self.transcribing_path(media_id))
            .is_ok_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)))
    }

    fn peaks_path(&self, media_id: &str) -> PathBuf {
        self.dir
            .join("index")
            .join(format!("peaks-{media_id}.json"))
    }

    pub fn peaks(&self, media_id: &str) -> Result<Option<Peaks>> {
        let path = self.peaks_path(media_id);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
    }

    /// Compact JSON: one number per 40 ms.
    pub fn save_peaks(&self, media_id: &str, peaks: &Peaks) -> Result<()> {
        fs::create_dir_all(self.dir.join("index"))?;
        let mut text = serde_json::to_string(peaks)?;
        text.push('\n');
        write_atomic(&self.peaks_path(media_id), text.as_bytes())
    }
}

/// Target names and media ids end up in file names and in FFmpeg's filter
/// graph, so a hand-edited `project.json` can't be allowed to smuggle a path
/// or a filter in through them.
fn check_names(file: &ProjectFile) -> Result<()> {
    for t in &file.targets {
        let safe = (1..=32).contains(&t.name.len())
            && t.name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !safe {
            return Err(conflict(format!(
                "project.json has an output target name DenkoCut can't use: {:?}. A target name is 1 to 32 letters, digits, '-' or '_'.",
                t.name
            )));
        }
    }
    for m in &file.media {
        // "m12", or "m12-k3f9qz" in format 4: digits, then a computer's tag.
        let rest = m.id.strip_prefix('m').unwrap_or("");
        let (digits, tag) = rest.split_once('-').unwrap_or((rest, "x"));
        let usable = !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !tag.is_empty()
            && tag
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if !usable {
            return Err(conflict(format!(
                "project.json has a media id DenkoCut can't use: {:?}. A media id is 'm' followed by digits, like m1, and in a synced project a dash and the computer's tag, like m1-k3f9qz.",
                m.id
            )));
        }
    }
    Ok(())
}

fn media_kind_for(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if VIDEO_EXT.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else if AUDIO_EXT.contains(&ext.as_str()) {
        Some(MediaKind::Audio)
    } else if IMAGE_EXT.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else {
        None
    }
}

/// Each file to consider, with whether it was named directly (true) or found
/// in a named folder (false). A folder contributes the media files directly
/// inside it, sorted; folders inside it are left alone.
fn expand(paths: &[PathBuf]) -> Result<Vec<(PathBuf, bool)>> {
    let mut out = Vec::new();
    for path in paths {
        if !path.is_dir() {
            out.push((path.clone(), true));
            continue;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(path)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file() && media_kind_for(p).is_some())
            .collect();
        files.sort();
        out.extend(files.into_iter().map(|f| (f, false)));
    }
    Ok(out)
}

/// A new project only goes into a folder that is missing or empty, so it
/// never mixes with someone's files.
fn require_empty(folder: &Path) -> Result<()> {
    let has_entries = folder.is_dir() && fs::read_dir(folder)?.next().is_some();
    if has_entries || folder.is_file() {
        return Err(conflict(format!(
            "{} already exists and isn't empty. Choose a new folder.",
            folder.display()
        )));
    }
    Ok(())
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    if !from.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if path.is_dir() {
            copy_dir(&path, &to.join(name))?;
        } else {
            fs::copy(&path, to.join(name))?;
        }
    }
    Ok(())
}

/// One spelling per file: absolute, symlinks and `..` resolved.
fn resolve(path: &Path) -> PathBuf {
    path.canonicalize()
        .map(simplify_path)
        .unwrap_or_else(|_| path.to_path_buf())
}

/// How `project.json` records a media file: relative to the project's folder
/// with forward slashes when inside it, so the folder can move; otherwise the
/// absolute path.
fn stored_path(root: &Path, file: &Path) -> String {
    match file.strip_prefix(root) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => file.to_string_lossy().to_string(),
    }
}

/// On Windows, `canonicalize` returns `\\?\C:\...` paths, which FFmpeg and
/// people find confusing. Strip that prefix when it's safe to.
fn simplify_path(p: PathBuf) -> PathBuf {
    let text = p.to_string_lossy().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => p,
    }
}

/// A fast content fingerprint: size plus the first and last mebibyte.
pub(crate) fn fingerprint(path: &Path) -> Result<String> {
    const CHUNK: u64 = 1024 * 1024;
    let mut f = fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    let mut buf = vec![0u8; CHUNK.min(size) as usize];
    f.read_exact(&mut buf)?;
    hasher.update(&buf);
    if size > CHUNK {
        let tail = CHUNK.min(size - CHUNK);
        f.seek(SeekFrom::End(-(tail as i64)))?;
        let mut buf = vec![0u8; tail as usize];
        f.read_exact(&mut buf)?;
        hasher.update(&buf);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().take(12).map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absolute(parts: &[&str]) -> PathBuf {
        let mut p = if cfg!(windows) {
            PathBuf::from(r"C:\")
        } else {
            PathBuf::from("/")
        };
        p.extend(parts);
        p
    }

    #[test]
    fn files_inside_the_folder_are_stored_relative_with_forward_slashes() {
        let root = absolute(&["clips"]);
        assert_eq!(
            stored_path(&root, &root.join("day 2").join("take.mp4")),
            "day 2/take.mp4"
        );
    }

    #[test]
    fn files_outside_the_folder_are_stored_absolute() {
        let root = absolute(&["clips"]);
        let outside = absolute(&["broll", "city.mp4"]);
        assert_eq!(
            stored_path(&root, &outside),
            outside.to_string_lossy().to_string()
        );
    }

    /// A project in a fresh folder with one clip, `a.mp4`, already in it.
    fn project_with_one_clip(name: &str) -> Project {
        let root = std::env::temp_dir().join(format!("denkocut-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.mp4"), b"not really a video").unwrap();
        let root = resolve(&root);
        Project {
            dir: root.join(PROJECT_DIR),
            root,
            file: ProjectFile {
                format_version: FIRST_FORMAT,
                name: name.into(),
                engine_version: ENGINE_VERSION.into(),
                created: String::new(),
                media: vec![MediaItem {
                    id: "m1".into(),
                    path: "a.mp4".into(),
                    fingerprint: String::new(),
                    kind: MediaKind::Video,
                    starts_left_out: false,
                    info: probe::MediaInfo::default(),
                }],
                targets: default_targets(),
                current_version: None,
                default_crossfade_frames: None,
                agents_see_stills: false,
            },
        }
    }

    #[test]
    fn a_file_already_in_the_project_is_not_added_again_under_another_spelling() {
        let mut project = project_with_one_clip("dedupe");
        let respelled = project.root.join("sub").join("..").join("a.mp4");
        let outcome = project
            .add_media(
                &Tools::locate(),
                &[respelled.clone(), respelled],
                false,
                &|_| {},
            )
            .unwrap();
        assert!(outcome.added.is_empty());
        assert_eq!(outcome.skipped, vec!["a.mp4: already in the project"]);
        assert_eq!(project.file.media.len(), 1);
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn missing_and_unsupported_files_are_skipped_with_a_reason() {
        let mut project = project_with_one_clip("skip");
        fs::write(project.root.join("notes.txt"), b"hello").unwrap();
        let outcome = project
            .add_media(
                &Tools::locate(),
                &[
                    project.root.join("notes.txt"),
                    project.root.join("gone.mp4"),
                ],
                false,
                &|_| {},
            )
            .unwrap();
        assert!(outcome.added.is_empty());
        assert_eq!(outcome.skipped.len(), 2);
        assert_eq!(
            outcome.skipped[0],
            "notes.txt: not a video, audio or image file"
        );
        assert!(outcome.skipped[1].ends_with("gone.mp4: file not found"));
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn a_second_transcription_of_a_clip_waits_for_the_first() {
        let project = project_with_one_clip("transcribing");
        assert!(!project.transcribing("m1"));
        let first = project
            .lock_transcribing("m1", || panic!("nothing to wait for"))
            .unwrap();
        assert!(project.transcribing("m1"));

        let (waited, told) = std::sync::mpsc::channel();
        let (done, finished) = std::sync::mpsc::channel();
        let other = project.clone();
        let second = std::thread::spawn(move || {
            let held = other
                .lock_transcribing("m1", || waited.send(()).unwrap())
                .unwrap();
            done.send(()).unwrap();
            drop(held);
        });
        told.recv_timeout(Duration::from_secs(5))
            .expect("the second one says it waits");
        assert!(
            finished.recv_timeout(Duration::from_millis(200)).is_err(),
            "it waits while the first holds the clip"
        );
        drop(first);
        finished
            .recv_timeout(Duration::from_secs(5))
            .expect("it goes on once the first is done");
        second.join().unwrap();
        assert!(!project.transcribing("m1"));
        let _ = fs::remove_dir_all(&project.root);
    }

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("denkocut-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn a_copy_points_at_the_original_footage_and_keeps_the_edit() {
        let mut project = project_with_one_clip("copy-from");
        let elsewhere = scratch("copy-broll");
        fs::create_dir_all(&elsewhere).unwrap();
        let broll = resolve(&elsewhere).join("city.mp4");
        fs::write(&broll, b"not really a video either").unwrap();
        project.file.media.push(MediaItem {
            id: "m2".into(),
            path: broll.to_string_lossy().to_string(),
            fingerprint: String::new(),
            kind: MediaKind::Video,
            starts_left_out: false,
            info: probe::MediaInfo::default(),
        });
        project.save().unwrap();
        fs::write(project.history_path(), "").unwrap();
        project
            .propose(
                &Author::parse("human"),
                "test",
                Operation::SetClipEnabled {
                    media_id: "m1".into(),
                    enabled: false,
                },
            )
            .unwrap();
        fs::create_dir_all(project.dir.join("index")).unwrap();
        fs::write(project.dir.join("index").join("transcript-m1.json"), b"{}").unwrap();

        let to = scratch("copy-to").join("Launch copy");
        let copy = project.save_copy(&to).unwrap();
        let reopened = Project::open(&to).unwrap();

        assert_eq!(reopened.file.name, "Launch copy");
        let originals = [project.root.join("a.mp4"), broll];
        for (item, original) in reopened.file.media.iter().zip(&originals) {
            assert_eq!(&resolve(&reopened.media_path(item)), original);
        }
        assert_eq!(
            reopened.proposals().unwrap().len(),
            project.proposals().unwrap().len()
        );
        assert!(copy.dir.join("index").join("transcript-m1.json").is_file());
        assert!(copy.dir.join("cache").is_dir() && copy.dir.join("renders").is_dir());
        for path in [project.root.clone(), elsewhere, to] {
            let _ = fs::remove_dir_all(path);
        }
    }

    #[test]
    fn a_copy_never_goes_into_a_folder_with_files() {
        let project = project_with_one_clip("copy-busy");
        let busy = scratch("copy-busy-target");
        fs::create_dir_all(&busy).unwrap();
        fs::write(busy.join("notes.txt"), b"keep me").unwrap();
        assert!(project.save_copy(&busy).is_err());
        assert!(!busy.join(PROJECT_DIR).exists());
        for path in [project.root.clone(), busy] {
            let _ = fs::remove_dir_all(path);
        }
    }

    #[test]
    fn a_new_project_refuses_a_folder_that_has_files() {
        let folder = scratch("new-busy");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("take1.mp4"), b"someone's footage").unwrap();
        let result = Project::init(&Tools::locate(), &folder, true, false, &|_| {});
        assert!(result.is_err());
        assert!(!folder.join(PROJECT_DIR).exists());
        let _ = fs::remove_dir_all(folder);
    }

    fn open_with(target: &str, media_id: &str) -> Result<Project> {
        let project = project_with_one_clip(&format!("names-{}", target.len() + media_id.len()));
        let mut file = project.file.clone();
        file.targets[0].name = target.into();
        file.media[0].id = media_id.into();
        fs::create_dir_all(&project.dir).unwrap();
        fs::write(
            project.dir.join("project.json"),
            serde_json::to_string(&file).unwrap(),
        )
        .unwrap();
        let opened = Project::open(&project.root);
        let _ = fs::remove_dir_all(&project.root);
        opened
    }

    #[test]
    fn a_project_with_an_unsafe_target_name_or_media_id_is_refused() {
        assert!(open_with("16x9", "m1").is_ok());
        assert!(
            open_with("16x9", "m12-k3f9qz").is_ok(),
            "a synced project's id"
        );
        for bad in [r"..\..\escaped", "a,hflip", "", "x y", &"a".repeat(33)] {
            let err = open_with(bad, "m1").unwrap_err().to_string();
            assert!(err.contains("target name"), "{bad}: {err}");
        }
        for bad in [
            "m", "x1", "m1;", "m1/2", "../m1", "m1-", "m-abc", "m1-K3", "m1-a/b",
        ] {
            let err = open_with("16x9", bad).unwrap_err().to_string();
            assert!(err.contains("media id"), "{bad}: {err}");
        }
    }

    fn cut_m1(start: f64) -> Operation {
        Operation::RemoveRanges {
            ranges: vec![crate::model::TimeRange {
                media_id: "m1".into(),
                start,
                end: start + 0.1,
            }],
            label: "manual".into(),
        }
    }

    #[test]
    fn proposals_made_at_the_same_time_get_unique_ids_and_whole_lines() {
        let project = project_with_one_clip("parallel");
        project.save().unwrap();
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let root = project.root.clone();
                std::thread::spawn(move || {
                    for k in 0..6 {
                        let mut p = Project::open(&root).unwrap();
                        let id = p
                            .propose(
                                &Author::human(),
                                "parallel",
                                cut_m1(t as f64 + k as f64 / 20.0),
                            )
                            .unwrap();
                        p.decide(&id, Decision::Apply, &Author::human()).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let text = fs::read_to_string(project.history_path()).unwrap();
        for line in text.lines() {
            serde_json::from_str::<Event>(line).unwrap();
        }
        let mut ids: Vec<String> = project
            .proposals()
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids.len(), 48);
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 48, "every proposal id is unique");
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn reading_the_edit_writes_nothing_and_changes_refresh_edit_json() {
        let mut project = project_with_one_clip("edit-cache");
        project.save().unwrap();
        let id = project
            .propose(&Author::human(), "cut", cut_m1(1.0))
            .unwrap();
        project
            .decide(&id, Decision::Apply, &Author::human())
            .unwrap();
        let cached: Edit =
            serde_json::from_slice(&fs::read(project.dir.join("edit.json")).unwrap()).unwrap();
        assert_eq!(cached.applied, vec![id]);
        fs::remove_file(project.dir.join("edit.json")).unwrap();
        project.edit().unwrap();
        project.proposals().unwrap();
        assert!(!project.dir.join("edit.json").exists());
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn a_torn_last_line_is_set_aside_not_fatal() {
        let mut project = project_with_one_clip("torn");
        project.save().unwrap();
        project
            .propose(&Author::human(), "first", cut_m1(1.0))
            .unwrap();
        // A crash in the middle of writing leaves half a line.
        let mut f = OpenOptions::new()
            .append(true)
            .open(project.history_path())
            .unwrap();
        f.write_all(br#"{"event":"propose","id":"p2","ti"#).unwrap();
        drop(f);

        let (events, warning) = project.events_checked().unwrap();
        assert_eq!(events.len(), 1);
        assert!(warning.unwrap().contains("last line"));

        let id = project
            .propose(&Author::human(), "second", cut_m1(2.0))
            .unwrap();
        assert_eq!(id, "p2");
        let (events, warning) = project.events_checked().unwrap();
        assert_eq!((events.len(), warning), (2, None));
        let set_aside = fs::read_to_string(project.dir.join("history.broken")).unwrap();
        assert!(set_aside.contains(r#""id":"p2","ti"#));
        let _ = fs::remove_dir_all(&project.root);
    }

    fn lock_v1(project: &mut Project, locked: bool) -> String {
        let id = project
            .propose(
                &Author::human(),
                "lock",
                Operation::SetTrack {
                    id: "v1".into(),
                    hidden: None,
                    muted: None,
                    locked: Some(locked),
                },
            )
            .unwrap();
        project
            .decide(&id, Decision::Apply, &Author::human())
            .unwrap();
        id
    }

    #[test]
    fn a_locked_track_refuses_apply_and_undo_until_unlocked() {
        let mut project = project_with_one_clip("locks");
        project.save().unwrap();
        let human = Author::human();
        let applied = project.propose(&human, "cut", cut_m1(1.0)).unwrap();
        project.decide(&applied, Decision::Apply, &human).unwrap();
        let pending = project.propose(&human, "cut", cut_m1(2.0)).unwrap();
        lock_v1(&mut project, true);

        let apply = project.decide(&pending, Decision::Apply, &human);
        assert!(apply.unwrap_err().to_string().contains("V1 is locked"));
        let undo = project.decide(&applied, Decision::Undo, &human);
        assert!(undo.unwrap_err().to_string().contains("V1 is locked"));
        // Rejecting changes nothing, so it's fine.
        let other = project.propose(&human, "cut", cut_m1(3.0)).unwrap();
        project.decide(&other, Decision::Reject, &human).unwrap();

        // Unlocking is the one change a locked track takes.
        lock_v1(&mut project, false);
        project.decide(&pending, Decision::Apply, &human).unwrap();
        project.decide(&applied, Decision::Undo, &human).unwrap();
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn what_a_change_touches_includes_the_main_video_when_a_clip_leaves_it() {
        let edit = edit::base_edit(&[]);
        let place = |leave_out_of_main| Operation::Place {
            track: "v2".into(),
            new_track: false,
            media_id: "m2".into(),
            at: crate::model::SourcePoint {
                media_id: "m1".into(),
                time: 0.0,
            },
            src_in: 0.0,
            length: 1.0,
            gain_db: 0.0,
            leave_out_of_main,
            reanchor: vec![],
        };
        assert_eq!(place(false).tracks_touched(&edit), vec!["v2"]);
        assert_eq!(place(true).tracks_touched(&edit), vec!["v2", "v1"]);
        assert_eq!(cut_m1(0.0).tracks_touched(&edit), vec!["v1"]);
        let unlock = Operation::SetTrack {
            id: "v2".into(),
            hidden: None,
            muted: None,
            locked: Some(false),
        };
        assert!(unlock.tracks_touched(&edit).is_empty());
    }

    #[test]
    fn clean_refuses_to_propose_on_a_locked_main_video() {
        let mut project = project_with_one_clip("clean-locked");
        project.save().unwrap();
        let word = |i: usize, text: &str| crate::model::Word {
            id: format!("m1.w{i}"),
            start: i as f64,
            end: i as f64 + 0.4,
            text: text.into(),
        };
        project.file.media[0].info.duration = 10.0;
        project.save().unwrap();
        project
            .save_transcript(&Transcript {
                media_id: "m1".into(),
                language: None,
                model: String::new(),
                words: vec![
                    word(0, "So"),
                    word(1, "um"),
                    word(2, "today"),
                    word(3, "we"),
                ],
            })
            .unwrap();
        lock_v1(&mut project, true);
        let opts = crate::analyze::CleanOptions {
            pauses: false,
            ..Default::default()
        };
        let result =
            crate::analyze::clean(&Tools::default(), &mut project, &opts, &Author::human());
        assert!(result.unwrap_err().to_string().contains("V1 is locked"));
        lock_v1(&mut project, false);
        let created =
            crate::analyze::clean(&Tools::default(), &mut project, &opts, &Author::human())
                .unwrap();
        assert_eq!(
            created.len(),
            1,
            "the filler word is proposed once unlocked"
        );
        let _ = fs::remove_dir_all(&project.root);
    }

    fn format_on_disk(project: &Project) -> u32 {
        let text = fs::read(project.dir.join("project.json")).unwrap();
        serde_json::from_slice::<ProjectFile>(&text)
            .unwrap()
            .format_version
    }

    #[test]
    fn the_format_moves_to_2_only_with_the_first_change_format_1_cant_read() {
        let mut project = project_with_one_clip("format");
        project.save().unwrap();
        project
            .propose(&Author::human(), "cut", cut_m1(1.0))
            .unwrap();
        assert_eq!(
            (project.file.format_version, format_on_disk(&project)),
            (1, 1)
        );

        let place = Operation::Place {
            track: "v2".into(),
            new_track: false,
            media_id: "m1".into(),
            at: crate::model::SourcePoint {
                media_id: "m1".into(),
                time: 0.0,
            },
            src_in: 0.0,
            length: 1.0,
            gain_db: 0.0,
            leave_out_of_main: false,
            reanchor: vec![],
        };
        project.propose(&Author::human(), "place", place).unwrap();
        // The open project agrees with the file, so a later save keeps format 2.
        assert_eq!(
            (project.file.format_version, format_on_disk(&project)),
            (2, 2)
        );
        project.save().unwrap();
        assert_eq!(format_on_disk(&project), 2);
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn a_project_from_a_newer_engine_is_refused() {
        let mut project = project_with_one_clip("format-newer");
        project.file.format_version = FORMAT_VERSION + 1;
        project.save().unwrap();
        let err = Project::open(&project.root).unwrap_err().to_string();
        assert!(
            err.contains(&format!("format version {}", FORMAT_VERSION + 1)),
            "{err}"
        );
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn init_creates_a_folder_that_does_not_exist_yet() {
        let parent = scratch("new-missing");
        let folder = parent.join("DenkoCut").join("Untitled project");
        let (project, outcome) =
            Project::init(&Tools::locate(), &folder, false, false, &|_| {}).unwrap();
        assert!(outcome.created);
        assert!(project.file.media.is_empty());
        assert_eq!(project.file.name, "Untitled project");
        assert!(Project::exists(&folder));
        let _ = fs::remove_dir_all(parent);
    }

    #[test]
    fn a_command_holding_the_edit_lock_can_still_propose_and_decide() {
        let project = project_with_one_clip("nested-lock");
        project.save().unwrap();
        let held = Project::edit_lock(&project.root).unwrap();
        let mut p = Project::open(&project.root).unwrap();
        let id = p.propose(&Author::human(), "cut", cut_m1(1.0)).unwrap();
        p.decide(&id, Decision::Apply, &Author::human()).unwrap();
        drop(held);
        let root = project.root.clone();
        std::thread::spawn(move || Project::edit_lock(&root).map(|_| ()))
            .join()
            .unwrap()
            .unwrap();
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn a_change_waits_for_another_writer_then_gives_up_with_conflict() {
        let project = project_with_one_clip("busy-lock");
        project.save().unwrap();
        let held = Project::edit_lock(&project.root).unwrap();
        let mut other = project.clone();
        let refused =
            std::thread::spawn(move || other.propose(&Author::human(), "cut", cut_m1(1.0)))
                .join()
                .unwrap()
                .unwrap_err();
        assert_eq!(refused.code(), crate::error::Code::Conflict);
        drop(held);
        let mut p = Project::open(&project.root).unwrap();
        p.propose(&Author::human(), "cut", cut_m1(1.0)).unwrap();
        let _ = fs::remove_dir_all(&project.root);
    }

    fn set_length(item: &str, length: f64) -> Operation {
        Operation::SetPlaced {
            id: item.into(),
            at: None,
            src_in: None,
            length: Some(length),
            speed: None,
            gain_db: None,
        }
    }

    #[test]
    fn applying_a_change_worked_out_before_another_changed_the_same_item_is_refused() {
        let project = project_with_one_clip("stale-apply");
        project.save().unwrap();
        let mut p = Project::open(&project.root).unwrap();
        let (a, b) = (Author::parse("agent:a"), Author::parse("agent:b"));
        let older = p.propose(&a, "shorter", set_length("p9", 2.0)).unwrap();
        let cut = p.propose(&a, "tighten", cut_m1(1.0)).unwrap();
        let newer = p.propose(&b, "longer", set_length("p9", 4.0)).unwrap();
        p.decide(&newer, Decision::Apply, &Author::human()).unwrap();

        let refused = p
            .decide(&older, Decision::Apply, &Author::human())
            .unwrap_err();
        assert_eq!(refused.code(), crate::error::Code::Conflict);
        assert!(refused.to_string().contains(&newer), "{refused}");
        // A cut points at the source footage, so it's never stale.
        p.decide(&cut, Decision::Apply, &Author::human()).unwrap();
        // Undoing the newer change counts as changing the item too.
        let again = p.propose(&a, "shorter", set_length("p9", 3.0)).unwrap();
        p.decide(&newer, Decision::Undo, &Author::human()).unwrap();
        assert!(p.decide(&again, Decision::Apply, &Author::human()).is_err());
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn apply_all_leaves_stale_proposals_pending_and_says_which() {
        let project = project_with_one_clip("stale-all");
        project.save().unwrap();
        let mut p = Project::open(&project.root).unwrap();
        let human = Author::human();
        let first = p.propose(&human, "a", set_length("p9", 2.0)).unwrap();
        let second = p.propose(&human, "b", set_length("p9", 4.0)).unwrap();
        let cut = p.propose(&human, "c", cut_m1(1.0)).unwrap();
        let ctx = crate::commands::Ctx::new(human, std::sync::Arc::new(|_: &str| {}));
        let out = crate::commands::run_json(
            "apply",
            serde_json::json!({ "project": project.root, "all": true }),
            &ctx,
        )
        .unwrap();
        // Applying the first moved the item on, so the second waits.
        assert_eq!(out["decided"], serde_json::json!([first, cut]));
        assert_eq!(out["stale"], serde_json::json!([second]));
        let _ = fs::remove_dir_all(&project.root);
    }

    #[test]
    fn writers_on_several_threads_never_lose_or_interleave_a_change() {
        let project = project_with_one_clip("many-writers");
        project.save().unwrap();
        let writers: Vec<_> = (0..8)
            .map(|w| {
                let root = project.root.clone();
                std::thread::spawn(move || {
                    for k in 0..6 {
                        let _lock = Project::edit_lock(&root).unwrap();
                        let mut p = Project::open(&root).unwrap();
                        let before = p.proposals().unwrap().len();
                        p.propose(&Author::human(), "cut", cut_m1(w as f64 + k as f64 * 0.1))
                            .unwrap();
                        // Nobody wrote between this writer's read and its write.
                        assert_eq!(p.proposals().unwrap().len(), before + 1);
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let proposals = Project::open(&project.root).unwrap().proposals().unwrap();
        let ids: std::collections::HashSet<_> = proposals.iter().map(|p| p.id.clone()).collect();
        assert_eq!((proposals.len(), ids.len()), (48, 48));
        let _ = fs::remove_dir_all(&project.root);
    }
}
