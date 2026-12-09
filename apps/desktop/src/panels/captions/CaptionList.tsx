// SPDX-License-Identifier: AGPL-3.0-only
// The playing caption is marked by the playback clock straight on the page,
// so playing never re-renders the list. Rows off screen skip layout and
// paint, so thousands of captions stay fast.

import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { CaptionSettings, TimelineV2 } from "../../engine/timeline";
import { clock } from "../../lib/format";
import { usePreviewShape } from "../../player/shape";
import { playback, playheadNow } from "../../state/playback";
import { refresh } from "../../state/tasks";
import { useApp } from "../../state/store";
import { Button } from "../../ui/Button";
import { EmptyState, Spinner } from "../../ui/bits";
import { SwitchRow } from "../../ui/controls";
import { isMenuKey, openContextMenu } from "../../ui/ContextMenu";
import type { MenuEntry } from "../../ui/Menu";
import type { Target } from "../../engine";
import { setCaptionBreak, setCaptionText, updateCaptions } from "./actions";
import { countNote, cueAt } from "./logic";

type Cue = TimelineV2["captions"]["cues"][number];

const CANT_EDIT = "This version of the engine can't edit captions. Update DenkoCut to edit them.";

/** Sets how many characters fit. */
type Look = Pick<CaptionSettings, "style" | "size" | "case" | "lines">;

function tidy(text: string): string {
  return text
    .split("\n")
    .map((line) => line.replace(/\s+/g, " ").trim())
    .filter(Boolean)
    .join("\n");
}

function CaptionEditor({ cue, look, onDone }: { cue: Cue; look: Look; onDone: (text: string | null, viaKey: boolean) => void }) {
  const [value, setValue] = useState(cue.text);
  const ref = useRef<HTMLTextAreaElement>(null);
  const done = useRef(false);
  const count = countNote(value, look);
  const countId = `cap-count-${cue.id}`;

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);

  const finish = (save: boolean, viaKey: boolean) => {
    if (done.current) return;
    done.current = true;
    const text = tidy(value);
    onDone(save && text && text !== tidy(cue.text) ? text : null, viaKey);
  };

  return (
    <>
      <textarea
        ref={ref}
        className="cap-input"
        rows={Math.max(1, Math.ceil(value.length / 34))}
        value={value}
        aria-label={`Caption at ${clock(cue.start)}`}
        aria-describedby={countId}
        aria-invalid={count.over || undefined}
        onChange={(e) => setValue(e.target.value)}
        onBlur={() => finish(true, false)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            finish(true, true);
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            finish(false, true);
          }
        }}
      />
      <div className="cap-meta">
        <span id={countId} className={count.over ? "cap-count over" : "cap-count"}>
          {count.text}
        </span>
      </div>
    </>
  );
}

function clearBreaks(cue: Cue): Promise<unknown> {
  return (cue.breaks ?? []).reduce<Promise<unknown>>((done, b) => done.then(() => setCaptionBreak({ clear: b.word })), Promise.resolve());
}

const CaptionRow = memo(function CaptionRow({
  cue,
  index,
  look,
  tabbable,
  last,
  shape,
  onFocusRow,
}: {
  cue: Cue;
  index: number;
  look: Look;
  tabbable: boolean;
  last: boolean;
  shape: Target;
  onFocusRow: (index: number) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState<string | null>(null);
  const textRef = useRef<HTMLDivElement>(null);
  const id = cue.id;
  const refocus = useRef(false);

  // Back on the caption after Enter or Escape, so the keyboard carries on from here.
  useEffect(() => {
    if (!editing && refocus.current) {
      refocus.current = false;
      textRef.current?.focus();
    }
  }, [editing]);

  const done = (text: string | null, viaKey: boolean) => {
    refocus.current = viaKey;
    setEditing(false);
    if (text !== null && id) {
      setSaving(text);
      void setCaptionText(id, text).finally(() => setSaving(null));
    }
  };

  const set = (cue.breaks?.length ?? 0) > 0;
  const openMenu = (at: { x: number; y: number } | Element) => {
    if (!id) return;
    const items: MenuEntry[] = [{ kind: "item", id: "cap.edit", label: "Edit caption", keys: "Enter", onSelect: () => setEditing(true) }];
    if (!last) items.push({ kind: "item", id: "cap.join", label: "Join with next caption", onSelect: () => void setCaptionBreak({ join: id, target: shape }) });
    if (set) items.push({ kind: "item", id: "cap.auto", label: "Let it break on its own", onSelect: () => void clearBreaks(cue) });
    openContextMenu("Caption", items, at, textRef.current);
  };

  return (
    <li className="cap-row" data-i={index}>
      <button
        type="button"
        className="cap-time"
        tabIndex={-1}
        aria-label={`Play from ${clock(cue.start)}`}
        onClick={() => {
          playback.seek(cue.start);
          playback.play();
        }}
      >
        {clock(cue.start)}
      </button>
      <div className="cap-body">
        {editing ? (
          <CaptionEditor cue={cue} look={look} onDone={done} />
        ) : (
          <div
            ref={textRef}
            role="button"
            className="cap-text"
            tabIndex={tabbable ? 0 : -1}
            aria-disabled={id ? undefined : true}
            data-tip={id ? undefined : CANT_EDIT}
            onFocus={() => {
              onFocusRow(index);
              if (!playback.playing) playback.seek(cue.start);
            }}
            onClick={() => id && setEditing(true)}
            onContextMenu={(e) => {
              e.preventDefault();
              openMenu({ x: e.clientX, y: e.clientY });
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && id) {
                e.preventDefault();
                setEditing(true);
              } else if (isMenuKey(e)) {
                e.preventDefault();
                openMenu(e.currentTarget);
              }
            }}
          >
            {saving ?? cue.text}
          </div>
        )}
        {(cue.edited || set) && !editing && id && (
          <div className="cap-meta">
            {cue.edited && (
              <>
                <span className="cap-badge">Edited</span>
                <button type="button" className="linkbtn" onClick={() => void setCaptionText(id, null)}>
                  Reset to transcript
                </button>
              </>
            )}
            {set && (
              <button type="button" className="linkbtn" onClick={() => void clearBreaks(cue)}>
                Let it break on its own
              </button>
            )}
          </div>
        )}
      </div>
    </li>
  );
});

/** The list is one Tab stop. */
function moveFocus(e: KeyboardEvent<HTMLOListElement>, count: number) {
  const from = (e.target as HTMLElement).closest<HTMLElement>(".cap-row");
  if (!from || !(e.target as HTMLElement).classList.contains("cap-text")) return;
  const i = Number(from.dataset.i);
  const to = e.key === "ArrowDown" ? i + 1 : e.key === "ArrowUp" ? i - 1 : e.key === "Home" ? 0 : e.key === "End" ? count - 1 : null;
  if (to === null) return;
  e.preventDefault();
  const row = e.currentTarget.children[Math.min(Math.max(0, to), count - 1)];
  row?.querySelector<HTMLElement>(".cap-text")?.focus();
}

/** Keeps the playing caption in view only if the list is being watched. */
function usePlayingRow(list: RefObject<HTMLOListElement | null>, cues: readonly Cue[]) {
  useEffect(() => {
    const ol = list.current;
    if (!ol) return;
    let shown = -1;
    for (const el of ol.querySelectorAll(".is-playing")) el.classList.remove("is-playing");
    const mark = (t: number, playing: boolean) => {
      const i = cueAt(cues, t);
      if (i === shown) return;
      const was = ol.children[shown];
      const now = ol.children[i];
      was?.classList.remove("is-playing");
      now?.classList.add("is-playing");
      shown = i;
      const scroller = ol.closest(".scroll");
      if (!playing || !now || !was || !scroller || ol.contains(document.activeElement)) return;
      const box = scroller.getBoundingClientRect();
      const r = was.getBoundingClientRect();
      if (r.bottom > box.top && r.top < box.bottom) now.scrollIntoView({ block: "nearest" });
    };
    mark(playheadNow(), playback.playing);
    return playback.subscribe((t, playing) => mark(t, playing));
  }, [list, cues]);
}

export function CaptionList({ settings }: { settings: CaptionSettings }) {
  const timeline = useApp((s) => s.timeline);
  const error = useApp((s) => s.error);
  const transcribed = useApp((s) => s.status?.clips.some((c) => c.in_edit && c.transcribed) ?? false);
  const setTab = useApp((s) => s.setView);
  const shape = usePreviewShape();
  const [active, setActive] = useState(0);
  const list = useRef<HTMLOListElement>(null);
  const cues = timeline?.captions.cues ?? NO_CUES;
  const onFocusRow = useCallback((i: number) => setActive(i), []);
  const { style, size, case: letters, lines } = settings;
  const look = useMemo(() => ({ style, size, case: letters, lines }), [style, size, letters, lines]);
  usePlayingRow(list, settings.enabled ? cues : NO_CUES);

  let empty: ReactNode = null;
  if (!timeline) {
    empty = error ? (
      <EmptyState title="Couldn't read the captions" text={error} action={<Button onClick={() => void refresh()}>Try again</Button>} />
    ) : (
      <EmptyState title="Reading the captions" text={<Spinner small />} />
    );
  } else if (timeline.segments.length === 0) {
    empty = <EmptyState title="Nothing to caption yet" text="Put a video on V1, and the words said in it become captions." />;
  } else if (settings.enabled && !settings.horizontal && shape === "16x9") {
    // The list reads the preview's timeline: a 16:9 one has none while they're off there.
    empty = <EmptyState title="Captions are off on 16:9 video" text="9:16 exports still show them. Turn on On 16:9 video to edit them here." />;
  } else if (cues.length === 0 && !transcribed) {
    empty = (
      <EmptyState
        title="Captions need a transcript"
        text="Transcribe the clips in the edit first."
        action={<Button onClick={() => setTab({ tab: "transcript" })}>Open Transcript</Button>}
      />
    );
  } else if (!settings.enabled) {
    empty = <EmptyState title="Captions are off" text="Turn on Show captions." />;
  } else if (cues.length === 0) {
    empty = <EmptyState title="No captions in the edit" text="No words are spoken in the footage the edit keeps." />;
  }

  return (
    <>
      <div className="cap-list-head">
        <div className="group-label">Captions</div>
      </div>
      <SwitchRow
        label="Follow the transcript"
        sub={settings.follow_transcript ? "Change a caption's words in the transcript and it goes back to them, even if you edited it" : "Captions you edit keep your text when the transcript changes"}
        checked={settings.follow_transcript}
        onChange={(on) => void updateCaptions({ follow_transcript: on })}
      />
      {empty ?? (
        <ol ref={list} className="cap-list" aria-label="Captions" onKeyDown={(e) => moveFocus(e, cues.length)}>
          {cues.map((cue, i) => (
            <CaptionRow
              key={cue.id ?? i}
              cue={cue}
              index={i}
              look={look}
              tabbable={i === Math.min(active, cues.length - 1)}
              last={i === cues.length - 1}
              shape={shape}
              onFocusRow={onFocusRow}
            />
          ))}
        </ol>
      )}
    </>
  );
}

const NO_CUES: Cue[] = [];
