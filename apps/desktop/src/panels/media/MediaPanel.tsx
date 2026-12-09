// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useState } from "react";
import { getPoster, type Clip } from "../../engine";
import { fileSrc, projectFilesAllowed } from "../../lib/bridge";
import type { TimelineV2 } from "../../engine/timeline";
import { clockShort, clipName, plural } from "../../lib/format";
import { placeMedia } from "../../state/edits";
import { playheadNow } from "../../state/playback";
import { importMedia } from "../../state/project";
import { useApp } from "../../state/store";
import { EmptyState, PanelHeader } from "../../ui/bits";
import { FindShots } from "./FindShots";
import { beginDrag } from "../../timeline/drag";
import { Button } from "../../ui/Button";
import { isMenuKey, openContextMenu } from "../../ui/ContextMenu";
import type { MenuEntry } from "../../ui/Menu";

type Group = { id: "video" | "audio" | "image"; label: string; clips: Clip[] };

function resolution(size: string | null | undefined): string | null {
  const match = size?.match(/^(\d+)x(\d+)$/);
  if (!match) {
    return null;
  }
  const short = Math.min(Number(match[1]), Number(match[2]));
  const names: Record<number, string> = { 2160: "4K", 1440: "1440p", 1080: "1080p", 720: "720p", 480: "480p" };
  return names[short] ?? size ?? null;
}

function framerate(fps: number | null | undefined): string | null {
  if (!fps) {
    return null;
  }
  const rounded = Math.round(fps);
  return Math.abs(fps - rounded) < 0.01 ? `${rounded} fps` : `${fps.toFixed(2)} fps`;
}

function shortNote(note: string): string {
  return /^No audio track/i.test(note) ? "No audio track" : note;
}

/** "3:58, 1080p, 30 fps", or the first problem found when the file was read. */
function metaOf(clip: Clip): { text: string; warning: boolean } {
  if (clip.warnings.length > 0) {
    return { text: shortNote(clip.warnings[0]!), warning: true };
  }
  const parts = [clip.kind === "image" ? null : clockShort(clip.duration), resolution(clip.size), clip.kind === "video" ? framerate(clip.fps) : null];
  return { text: parts.filter(Boolean).join(", "), warning: false };
}

function placedIds(timeline: TimelineV2 | null): Set<string> {
  const ids = new Set<string>();
  for (const track of timeline?.tracks ?? []) {
    for (const item of track.items) {
      if (item.status === "applied") ids.add(item.media_id);
    }
  }
  return ids;
}

function statusOf(clip: Clip, placed: Set<string>): string | null {
  return (clip.kind === "video" && clip.in_edit) || placed.has(clip.id) ? "In the edit" : null;
}

function groupsOf(clips: Clip[]): Group[] {
  const groups: Group[] = [
    { id: "video", label: "Video", clips: [] },
    { id: "audio", label: "Audio", clips: [] },
    { id: "image", label: "Images", clips: [] },
  ];
  for (const clip of clips) {
    const group = groups.find((g) => g.id === clip.kind) ?? groups[0]!;
    group.clips.push(clip);
  }
  for (const g of groups) {
    g.clips.sort((a, b) => Number(b.in_edit) - Number(a.in_edit) || clipName(a).localeCompare(clipName(b)));
  }
  return groups.filter((g) => g.clips.length > 0);
}

/** The places a drag would put a file, without dragging. */
function mediaEntries(clip: Clip): MenuEntry[] {
  const tl = useApp.getState().timeline;
  if (!tl) return [];
  const empty = tl.segments.length === 0;
  const entries: MenuEntry[] = [];
  if (clip.kind === "video") {
    const v1 = tl.tracks.find((t) => t.id === "v1");
    const shown = tl.segments.some((s) => s.media_id === clip.id && s.kind !== "gap");
    const end = tl.segments.at(-1)?.out_end ?? 0;
    entries.push({
      kind: "item",
      id: "media.main",
      label: empty ? "Make it the main video" : "Add to the end of the main video",
      disabled: shown ? "It's already in the main video" : v1?.locked ? "V1 is locked. Unlock it first" : false,
      onSelect: () => void placeMedia(clip.id, "v1", end),
    });
  }
  if (clip.kind !== "video" || !empty) {
    const fits = tl.tracks.filter((t) => !t.main && t.accepts.includes(clip.kind));
    // Sound goes on the first track under A1; pictures on the one just above V1.
    const track = clip.kind === "audio" ? fits[0] : fits.at(-1);
    entries.push({
      kind: "item",
      id: "media.playhead",
      label: "Place at the playhead",
      detail: track ? `On ${track.name}` : "On a new track",
      disabled: empty ? "Put a video in the main video first" : track?.locked ? `${track.name} is locked. Unlock it first` : false,
      onSelect: () => void placeMedia(clip.id, track?.id ?? "new", playheadNow()),
    });
  }
  return entries;
}

function Thumb({ clip }: { clip: Clip }) {
  const project = useApp((s) => s.project?.path);
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    if (!project || clip.kind === "audio") return;
    let live = true;
    // Shown only once the project's files may be loaded: a picture refused before then stays broken.
    Promise.all([getPoster(project, clip.id), projectFilesAllowed(project)])
      .then(([path]) => live && setSrc(fileSrc(path)))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [project, clip.id, clip.kind]);
  return (
    <span className={`thumb ${clip.kind}`} aria-hidden="true">
      {src && <img src={src} alt="" draggable={false} />}
    </span>
  );
}

function MediaRow({ clip, placed }: { clip: Clip; placed: Set<string> }) {
  const status = statusOf(clip, placed);
  const meta = metaOf(clip);
  const name = clipName(clip);
  return (
    <li>
      <div
        className={status ? "media used" : "media"}
        role="button"
        tabIndex={0}
        aria-haspopup="menu"
        aria-label={`${name}, ${meta.text}${status ? `, ${status}` : ""}`}
        data-tip={`${clip.path}. Drag it onto the timeline, or right-click to add it`}
        onPointerDown={(e) =>
          beginDrag(e.nativeEvent, e.currentTarget, {
            kind: clip.kind,
            label: name,
            length: clip.kind === "image" ? 4 : clip.duration,
            media: clip.id,
          })
        }
        onContextMenu={(e) => {
          e.preventDefault();
          openContextMenu(name, mediaEntries(clip), { x: e.clientX, y: e.clientY });
        }}
        onKeyDown={(e) => {
          if (!isMenuKey(e) && e.key !== "Enter" && e.key !== " ") return;
          e.preventDefault();
          openContextMenu(name, mediaEntries(clip), e.currentTarget);
        }}
      >
        <Thumb clip={clip} />
        <span className="mtext">
          <span className="name">{name}</span>
          <span className={meta.warning ? "m warn" : "m"}>{meta.text}</span>
        </span>
        {status && <span className="status">{status}</span>}
      </div>
    </li>
  );
}

/** One empty list, so the selector returns the same value while there's no project. */
const NO_CLIPS: Clip[] = [];

export function MediaPanel() {
  const clips = useApp((s) => s.status?.clips ?? NO_CLIPS);
  const timeline = useApp((s) => s.timeline);
  const placed = placedIds(timeline);
  const busy = useApp((s) => s.busy);
  const groups = groupsOf(clips);
  const add = (
    <Button icon="plus" keys="Mod+I" disabled={busy ? `${busy}…` : false} onClick={() => void importMedia()}>
      {busy === "Adding files" ? "Adding…" : "Add media"}
    </Button>
  );

  return (
    <>
      <PanelHeader id="side-panel-title" title="Media" sub={clips.length > 0 ? plural(clips.length, "file") : undefined} action={groups.length > 0 && add} />
      <div className="panel-body scroll">
        {groups.length === 0 ? (
          <EmptyState
            title="No media yet"
            text="Add video, audio or images from any folder. They're used where they are, never copied."
            action={add}
          />
        ) : (
          <>
            {clips.some((c) => c.kind !== "audio") && <FindShots />}
            {groups.map((g) => (
            <section key={g.id} aria-labelledby={`media-${g.id}`}>
              <h3 id={`media-${g.id}`} className="group-label">
                {g.label}
              </h3>
              <ul className="media-list">
                {g.clips.map((clip) => (
                  <MediaRow key={clip.id} clip={clip} placed={placed} />
                ))}
              </ul>
            </section>
            ))}
          </>
        )}
      </div>
    </>
  );
}
