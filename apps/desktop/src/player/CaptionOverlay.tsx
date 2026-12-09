// SPDX-License-Identifier: AGPL-3.0-only
// React renders the box from the settings; the playback clock writes the
// caption's words and the lit word straight to the page, so playing never
// re-renders anything here. While dragging, the caption follows the pointer by
// direct style writes; letting go saves the place once.

import { useEffect, useRef, type KeyboardEvent, type PointerEvent } from "react";
import { previewCaptions, updateCaptions, useCaptionLettering, useCaptionSettings, useCaptionWords, useLoadWords } from "../panels/captions/actions";
import { activeWord, clampPlace, cueAt, placeKey, wordsOf, wordTimes, type Span } from "../panels/captions/logic";
import { playback, playheadNow } from "../state/playback";
import { useApp } from "../state/store";
import { usePreviewShape } from "./shape";
import "../styles/captions.css";

/** In percent of the frame's height. */
function measure(box: HTMLElement): { y: number; half: number } | null {
  const frame = box.parentElement?.getBoundingClientRect();
  const r = box.getBoundingClientRect();
  if (!frame || frame.height <= 0) return null;
  return { y: ((r.top + r.height / 2 - frame.top) / frame.height) * 100, half: (r.height / 2 / frame.height) * 100 };
}

/**
 * As the export's box fits: balanced lines are shorter than the width they
 * wrapped in, which a block keeps. In em, so it scales with the frame.
 */
function hug(el: HTMLElement): void {
  el.style.width = "";
  const range = document.createRange();
  range.selectNodeContents(el);
  let left = Infinity;
  let right = -Infinity;
  for (const r of range.getClientRects()) {
    if (r.width === 0) continue;
    left = Math.min(left, r.left);
    right = Math.max(right, r.right);
  }
  if (right <= left) return;
  const style = getComputedStyle(el);
  const pad = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  // A hair over, so the longest line still fits after rounding.
  el.style.width = `${(right - left + pad) / parseFloat(style.fontSize) + 0.02}em`;
}

/** Centred on `y` (as the rendered style does), before React catches up. */
function show(box: HTMLElement, y: number) {
  box.style.top = `${y}%`;
  box.style.bottom = "auto";
  box.style.translate = "0 -50%";
}

export function CaptionOverlay() {
  const timeline = useApp((s) => s.timeline);
  const settings = useCaptionSettings();
  // The highlight style lights the spoken word; so does the older setting, on any style.
  const highlight = Boolean(settings?.highlight_word) || settings?.style === "highlight";
  useLoadWords(highlight);
  const words = useCaptionWords((s) => s.words);
  const lettering = useCaptionLettering(settings?.font);
  const box = useRef<HTMLDivElement>(null);
  const line = useRef<HTMLSpanElement>(null);
  const on = Boolean(settings?.enabled);
  const key = placeKey(usePreviewShape());
  const placed = settings?.[key] ?? 0;
  // The drag under way: where the pointer and the caption's middle started.
  const drag = useRef<{ pointer: number; y: number; half: number; to: number | null } | null>(null);

  useEffect(() => {
    const wrap = box.current;
    const el = line.current;
    if (!wrap || !el) return;
    const cues = on ? (timeline?.captions.cues ?? []) : [];
    const segments = timeline?.segments ?? [];
    let shown = -2;
    let spans: HTMLSpanElement[] = [];
    let times: Span[] | null = null;
    let lit = -1;
    const draw = (t: number) => {
      const i = cueAt(cues, t);
      if (i !== shown) {
        shown = i;
        lit = -1;
        spans = [];
        times = null;
        el.replaceChildren();
        if (i >= 0) {
          const cue = cues[i]!;
          const marked = new Set(cue.emphasis ?? []);
          // Line breaks as the engine wrote them (Lines: 2), words as spans to light, marked words in the emphasis colour.
          cue.text.split("\n").forEach((text, n) => {
            if (n > 0) el.append(document.createElement("br"));
            wordsOf(text).forEach((w, k) => {
              if (k > 0) el.append(" ");
              const span = document.createElement("span");
              span.className = marked.has(spans.length) ? "cw em" : "cw";
              span.textContent = w;
              el.append(span);
              spans.push(span);
            });
          });
          if (highlight) times = wordTimes(cue, words, segments);
        }
        el.toggleAttribute("data-lit", times !== null);
        // A caption moved off a face, or set under it, shows where the export burns it.
        const cue = i >= 0 ? cues[i] : null;
        if (cue?.position) wrap.dataset.pos = cue.position;
        else if (cue?.y != null) {
          wrap.dataset.pos = "y";
          wrap.style.setProperty("--cap-y", `${cue.y}%`);
        } else delete wrap.dataset.pos;
        // A phrase graphic shows these words, so the export leaves the caption out.
        wrap.hidden = !cue || cue.under_graphic === true;
        if (i >= 0) hug(el);
      }
      if (times) {
        const k = activeWord(times, t);
        if (k !== lit) {
          spans[lit]?.classList.remove("on");
          spans[k]?.classList.add("on");
          lit = k;
        }
      }
    };
    draw(playheadNow());
    return playback.subscribe((t) => draw(t));
    // A new style or case changes the words' widths, so the caption is drawn and measured again.
  }, [timeline, on, highlight, words, settings?.style, settings?.case, lettering.family]);

  const place = (y: number) => {
    if (box.current) show(box.current, y);
    previewCaptions({ [key]: y });
  };

  const onPointerDown = (e: PointerEvent<HTMLSpanElement>) => {
    const at = box.current && measure(box.current);
    if (e.button !== 0 || !at || drag.current) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { pointer: e.clientY, ...at, to: null };
  };
  const onPointerMove = (e: PointerEvent<HTMLSpanElement>) => {
    const d = drag.current;
    const frame = box.current?.parentElement?.getBoundingClientRect();
    if (!d || !frame || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const moved = e.clientY - d.pointer;
    // A click that wanders a pixel or two isn't a move.
    if (d.to === null && Math.abs(moved) < 3) return;
    d.to = clampPlace(d.y + (moved / frame.height) * 100, d.half);
    if (box.current) show(box.current, d.to);
  };
  // Letting go, or losing the pointer (the caption ended mid-drag): save once.
  const onLostPointerCapture = () => {
    const to = drag.current?.to ?? null;
    drag.current = null;
    if (to === null) return;
    place(to);
    void updateCaptions({ [key]: to });
  };

  const onKeyDown = (e: KeyboardEvent<HTMLSpanElement>) => {
    const step = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
    const at = box.current && measure(box.current);
    if (!step || !at) return;
    e.preventDefault();
    place(clampPlace((placed || at.y) + step * (e.shiftKey ? 5 : 1), at.half));
  };
  const onKeyUp = (e: KeyboardEvent<HTMLSpanElement>) => {
    if ((e.key === "ArrowUp" || e.key === "ArrowDown") && placed) void updateCaptions({ [key]: placed });
  };

  const cls = settings ? `cap-overlay pos-${settings.position} cs-${settings.style}${settings.case === "upper" ? " upper" : ""}` : "cap-overlay";
  // Boxed text in a colour other than white: a white highlight leaves the other words in it, as the export does.
  const tinted = settings?.style === "boxed" && !/^#ffffff(ff)?$/i.test(settings.box_text_color);
  return (
    <div
      ref={box}
      className={cls}
      data-hl={settings?.highlight_color}
      data-placed={placed ? true : undefined}
      data-tinted={tinted || undefined}
      style={{
        ["--cap-scale" as string]: (settings?.size ?? 100) / 100,
        ["--cap-box" as string]: settings?.box_color,
        ["--cap-text" as string]: settings?.box_text_color,
        ["--cap-em" as string]: settings?.emphasis_color || lettering.accent || "#ffd400",
        ["--cap-font" as string]: lettering.family ?? undefined,
        // Placed by hand: centred on its place, as the export burns it.
        ...(placed ? { top: `${placed}%`, bottom: "auto", translate: "0 -50%" } : {}),
      }}
      hidden
    >
      {/* The words aren't read out (the transcript has them); the caption is a vertical slider for its place. */}
      <span
        ref={line}
        className="cap-line"
        role="slider"
        tabIndex={0}
        aria-label="Caption position"
        aria-orientation="vertical"
        aria-valuemin={5}
        aria-valuemax={95}
        aria-valuenow={placed || undefined}
        aria-valuetext={placed ? `${placed}% down` : settings?.position === "under-face" ? "Under the face" : `At the ${settings?.position ?? "bottom"}`}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onLostPointerCapture={onLostPointerCapture}
        onKeyDown={onKeyDown}
        onKeyUp={onKeyUp}
      />
    </div>
  );
}
