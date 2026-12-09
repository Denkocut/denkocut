// SPDX-License-Identifier: AGPL-3.0-only
// It has to stay fast for a two-hour transcript, so:
// - paragraphs re-render only when what they show changes (`sig`), and the
//   ones off screen skip layout (content-visibility);
// - pointer and keyboard handling is one set of handlers on the document,
//   reading which word was hit from the DOM;
// - the hovered change and the playing word are written into one <style>
//   element outside React, so hovering and playback never re-render.

import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import { clip as shorten, clockShort, plural, seconds } from "../../lib/format";
import { hoverChange, hoveredChange, subscribeHover } from "../../state/marks";
import { playback, playheadNow } from "../../state/playback";
import { useApp } from "../../state/store";
import { Button } from "../../ui/Button";
import { isMenuKey, openContextMenu } from "../../ui/ContextMenu";
import { Icon } from "../../ui/Icon";
import { Menu, type MenuEntry } from "../../ui/Menu";
import { setCaptionBreak, setEmphasis, useCaptionSettings } from "../captions/actions";
import { captionsEndingWithin, emphasizedWords } from "../captions/logic";
import { usePreviewShape } from "../../player/shape";
import { bringBack, cutWords, spellWord } from "./data";
import { setTranscriptPick } from "../broll/pick";
import { CommentMarks } from "../review/TranscriptComments";
import { describeSelection, moveParagraph, moveSelection, wordAt, type DocParagraph, type DocWord, type SelectionInfo, type Token, type TranscriptDoc, type TrSelection } from "./model";

/** After the person scrolls or moves the selection, playback doesn't pull the view away for this long. */
const HANDS_OFF_MS = 2500;

function askAgent(quote: string, at: number | null): void {
  useApp.getState().setView({ agentHidden: false });
  const text = `About “${shorten(quote, 240)}”${at === null ? "" : ` at ${clockShort(at)}`}: `;
  const fill = (tries: number) => {
    const box = document.getElementById("composer");
    if (!(box instanceof HTMLTextAreaElement)) {
      if (tries > 0) window.setTimeout(() => fill(tries - 1), 50);
      return;
    }
    // Through the native setter and an input event, so a React-controlled box sees the change.
    const value = box.value.trim() ? `${box.value.trimEnd()}\n${text}` : text;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(box, value);
    box.dispatchEvent(new Event("input", { bubbles: true }));
    box.focus();
    box.setSelectionRange(value.length, value.length);
  };
  // A timer, not a frame: frames pause in a hidden window.
  window.setTimeout(() => fill(3), 0);
}

/** As the engine keeps it: one line, single spaces. */
const tidySpelling = (text: string) => text.split(/\s+/).filter(Boolean).join(" ");

/** `onDone` gets the new spelling, or null when nothing changed. */
function SpellForm({ word, onDone }: { word: DocWord; onDone: (text: string | null) => void }) {
  const [value, setValue] = useState(word.text);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    ref.current?.select();
  }, []);
  const save = () => {
    const text = tidySpelling(value);
    onDone(text && text !== word.text ? text : null);
  };
  return (
    <form
      className="tr-spell"
      onSubmit={(e) => {
        e.preventDefault();
        save();
      }}
    >
      <input
        ref={ref}
        id="tr-spell-input"
        className="field-input"
        value={value}
        maxLength={100}
        autoComplete="off"
        spellCheck
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onDone(null);
          }
        }}
      />
      <div className="tr-selrow">
        <label className="tr-selmeta" htmlFor="tr-spell-input">
          Spell “{shorten(word.text, 40)}” as
        </label>
        <Button variant="ghost" onClick={() => onDone(null)}>
          Cancel
        </Button>
        <Button variant="primary" type="submit">
          Save
        </Button>
      </div>
    </form>
  );
}

const Paragraph = memo(
  function Paragraph({ p, lo, hi, chip, inEdit }: { p: DocParagraph; lo: number; hi: number; chip: string | null; inEdit: boolean }) {
    const out: ReactNode[] = [];
    // Words that share a mark or the selection read as one phrase: the space between them takes the wash too.
    const look = (t: Token | undefined) => (t?.kind !== "word" ? null : t.index >= lo && t.index <= hi ? "sel" : t.mark ? `${t.mark}:${t.change ?? ""}` : null);
    let joinedBefore = false;
    p.tokens.forEach((t, i) => {
      if (t.kind === "word") {
        const kind = look(t);
        const joined = kind !== null && kind === look(p.tokens[i + 1]);
        const cls = ["w", t.mark ?? "", kind === "sel" ? "sel" : "", joined ? "jn" : "", joinedBefore ? "jp" : ""].filter(Boolean).join(" ");
        joinedBefore = joined;
        out.push(
          <span key={t.id} id={`tw-${t.id}`} className={cls} data-i={t.index} data-change={t.change ?? undefined}>
            {joined ? `${t.text} ` : t.text}
          </span>,
          joined ? null : " ",
        );
      } else {
        joinedBefore = false;
        const selected = chip === t.key || (lo >= 0 && t.lo >= lo && t.hi <= hi);
        const tip = t.waiting ? `A waiting change would cut this ${seconds(t.end - t.start)} pause` : t.text ? `Cut: “${shorten(t.text, 80)}”` : `Cut a ${seconds(t.end - t.start)} pause`;
        out.push(
          <span key={t.key} className={["chip", t.waiting ? "wait" : "", selected ? "sel" : ""].filter(Boolean).join(" ")} data-chip={t.key} data-change={t.change ?? undefined} data-tip={tip}>
            {t.label}
          </span>,
          " ",
        );
      }
    });
    return (
      <div className={inEdit ? "tr" : "tr out"} data-media={p.media}>
        {p.at !== null ? (
          <button type="button" className="tr-tc" tabIndex={-1} data-at={p.at} aria-label={`Play from ${clockShort(p.at)}`}>
            {clockShort(p.at)}
          </button>
        ) : (
          <span className="tr-tc none" aria-hidden="true" />
        )}
        <p>{out}</p>
      </div>
    );
  },
  (a, b) => a.p.key === b.p.key && a.p.sig === b.p.sig && a.lo === b.lo && a.hi === b.hi && a.chip === b.chip && a.inEdit === b.inEdit,
);

function useCaptionItems(): (doc: TranscriptDoc, sel: TrSelection | null, info: SelectionInfo | null) => MenuEntry[] {
  const settings = useCaptionSettings();
  const cues = useApp((s) => s.timeline?.captions.cues);
  const shape = usePreviewShape();
  return useCallback((doc: TranscriptDoc, sel: TrSelection | null, info: SelectionInfo | null): MenuEntry[] => {
    if (!info?.spec || !info.cuttable || sel?.kind !== "words" || !settings?.enabled || !cues?.length) return [];
    const words = doc.clips.find((c) => c.media === sel.media)?.words.slice(Math.min(sel.anchor, sel.focus), Math.max(sel.anchor, sel.focus) + 1) ?? [];
    const kept = words.filter((w) => w.kept);
    const ids = new Set(kept.map((w) => w.id));
    const last = kept.at(-1)?.id;
    const marked = emphasizedWords(cues);
    const on = kept.some((w) => marked.has(w.id));
    const spec = info.spec;
    const joins = captionsEndingWithin(cues, ids);
    const items: MenuEntry[] = [
      on
        ? { kind: "item", id: "tr.emphasis-off", label: "Stop emphasizing", onSelect: () => void setEmphasis(spec, true) }
        : { kind: "item", id: "tr.emphasis", label: "Emphasize in captions", onSelect: () => void setEmphasis(spec, false) },
    ];
    if (last) items.push({ kind: "item", id: "tr.caption-end", label: "End a caption here", onSelect: () => void setCaptionBreak({ after: last }) });
    if (joins.length > 0)
      items.push({
        kind: "item",
        id: "tr.caption-join",
        label: "Keep in one caption",
        onSelect: () => void joins.reduce<Promise<unknown>>((done, cue) => done.then(() => setCaptionBreak({ join: cue, target: shape })), Promise.resolve()),
      });
    return items;
  }, [settings?.enabled, cues, shape]);
}

function CaptionsButton({ items }: { items: MenuEntry[] }) {
  const ref = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  return (
    <>
      <Button ref={ref} variant="ghost" aria-haspopup="menu" aria-expanded={menu !== null} onClick={(e) => setMenu((m) => (m ? null : { keyboard: e.detail === 0 }))}>
        Captions
        <Icon name="caretDown" />
      </Button>
      <Menu open={menu !== null} anchor={ref} items={items} label="Captions" side="top" openedWithKeyboard={menu?.keyboard} onClose={() => setMenu(null)} />
    </>
  );
}

export function TranscriptDoc({ doc }: { doc: TranscriptDoc }) {
  const [sel, setSel] = useState<TrSelection | null>(null);
  // Any other selection ends the spelling.
  const [spelling, setSpelling] = useState<TrSelection | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const styleRef = useRef<HTMLStyleElement>(null);
  const docRef = useRef(doc);
  const handsOff = useRef(0);
  const drag = useRef<string | null>(null);
  const cutting = useRef(false);
  const rules = useRef({ lit: "", play: "", playing: null as string | null });

  const info = describeSelection(doc, sel);
  const captionItemsFor = useCaptionItems();
  const captionItems = captionItemsFor(doc, sel, info);
  const oneWord = (s: TrSelection | null): DocWord | null =>
    s?.kind === "words" && s.anchor === s.focus ? (docRef.current.clips.find((c) => c.media === s.media)?.words[s.focus] ?? null) : null;
  const word = oneWord(sel);
  const spellingWord = spelling !== null && spelling === sel ? word : null;
  const pickSpec = info?.spec ?? null;
  const pickQuote = info?.quote ?? "";
  useEffect(() => setTranscriptPick({ spec: pickSpec, quote: pickQuote }), [pickSpec, pickQuote]);

  // A chip that's gone (undone elsewhere) is no longer selected.
  useEffect(() => {
    if (sel?.kind === "chip" && !info) setSel(null);
  }, [sel, info]);

  const write = useCallback(() => {
    if (styleRef.current) styleRef.current.textContent = rules.current.lit + rules.current.play;
  }, []);

  const follow = useCallback((id: string) => {
    const el = document.getElementById(`tw-${id}`);
    const box = boxRef.current;
    if (!el || !box || drag.current || performance.now() - handsOff.current < HANDS_OFF_MS) return;
    const r = el.getBoundingClientRect();
    const b = box.getBoundingClientRect();
    if (r.top < b.top + 24 || r.bottom > b.bottom - 24) box.scrollTop += r.top - b.top - b.height * 0.3;
  }, []);

  const showPlaying = useCallback((t: number, moved = true) => {
    const id = wordAt(docRef.current, t);
    if (id === rules.current.playing) return;
    rules.current.playing = id;
    rules.current.play = id ? `#tw-${CSS.escape(id)}{--play:rgba(var(--fg),.1);color:var(--color-text-primary)}` : "";
    write();
    if (id && moved) follow(id);
  }, [write, follow]);

  // An edit can move every word in time; the view stays where it is.
  useLayoutEffect(() => {
    docRef.current = doc;
    rules.current.playing = null;
    showPlaying(playheadNow(), false);
  }, [doc, showPlaying]);

  useEffect(() => {
    // rules.current is never replaced, only its fields change.
    const r = rules.current;
    const light = (id: string | null) => {
      r.lit = id ? `.tr-doc [data-change="${CSS.escape(id)}"]{--lit:var(--color-mark-lit);--chip-lit:rgba(var(--fg),.14)}` : "";
      write();
    };
    light(hoveredChange());
    const unhover = subscribeHover(light);
    const unplay = playback.subscribe((t) => showPlaying(t));
    const up = () => {
      drag.current = null;
    };
    window.addEventListener("pointerup", up);
    return () => {
      unhover();
      unplay();
      window.removeEventListener("pointerup", up);
      if (r.lit) hoverChange(null);
    };
    // Once: showPlaying and write only read refs, so they never change.
  }, [write, showPlaying]);

  const elementOf = (next: TrSelection | null): Element | null => {
    if (!next || next.kind === "caret") return null;
    const clip = docRef.current.clips.find((c) => c.media === next.media);
    return next.kind === "chip" ? (boxRef.current?.querySelector(`[data-chip="${CSS.escape(next.key)}"]`) ?? null) : document.getElementById(`tw-${clip?.words[next.focus]?.id ?? ""}`);
  };

  const reveal = (next: TrSelection | null) => {
    elementOf(next)?.scrollIntoView({ block: "nearest" });
  };

  const choose = (next: TrSelection | null) => {
    handsOff.current = performance.now();
    setSel(next);
    reveal(next);
  };

  const cut = (s: TrSelection | null = sel, i: SelectionInfo | null = info) => {
    if (!i?.cuttable || !i.spec || !s || s.kind !== "words" || cutting.current) return;
    cutting.current = true;
    setSel({ kind: "caret", media: s.media, lo: Math.min(s.anchor, s.focus), hi: Math.max(s.anchor, s.focus) });
    void cutWords(i.spec, i.quote).finally(() => {
      cutting.current = false;
    });
    boxRef.current?.focus({ preventScroll: true });
  };

  const restore = (s: TrSelection | null = sel, i: SelectionInfo | null = info) => {
    if (!i?.restorable || !i.range || !s) return;
    const chip = i.chip;
    if (chip) setSel(chip.first >= 0 ? { kind: "words", media: chip.media, anchor: chip.first, focus: chip.last } : { kind: "caret", media: chip.media, lo: chip.lo, hi: chip.hi });
    void bringBack(i.range, i.quote);
    boxRef.current?.focus({ preventScroll: true });
  };

  const ask = (i: SelectionInfo | null = info) => {
    if (i) askAgent(i.quote || "this pause", i.at);
  };

  const spell = (s: TrSelection | null = sel) => {
    if (oneWord(s)) setSpelling(s);
  };

  const spelled = (text: string | null) => {
    if (text !== null && spellingWord) void spellWord(spellingWord.id, spellingWord.text, text);
    setSpelling(null);
    boxRef.current?.focus({ preventScroll: true });
  };

  const openMenu = (s: TrSelection | null, from: { x: number; y: number } | Element | null) => {
    const i = describeSelection(docRef.current, s);
    if (!i) return;
    const entries: MenuEntry[] = [];
    if (i.cuttable) entries.push({ kind: "item", id: "tr.cut", label: "Cut", keys: "Backspace", onSelect: () => cut(s, i) });
    if (i.restorable) entries.push({ kind: "item", id: "tr.restore", label: "Bring back", onSelect: () => restore(s, i) });
    if (oneWord(s)) entries.push({ kind: "item", id: "tr.spell", label: "Edit word", keys: "F2", onSelect: () => spell(s) });
    const captions = captionItemsFor(docRef.current, s, i);
    if (captions.length > 0) entries.push({ kind: "separator" }, ...captions);
    if (entries.length > 0) entries.push({ kind: "separator" });
    entries.push({ kind: "item", id: "tr.ask", label: "Ask the agent", onSelect: () => ask(i) });
    const at = from ?? boxRef.current;
    if (at) openContextMenu("Words", entries, at, boxRef.current);
  };

  const hit = (target: EventTarget): { media: string; index: number | null; chip: string | null; at: number | null } | null => {
    if (!(target instanceof Element)) return null;
    const media = target.closest<HTMLElement>("[data-media]")?.dataset.media;
    const word = target.closest<HTMLElement>("[data-i]");
    const chip = target.closest<HTMLElement>("[data-chip]");
    if (!media || (!word && !chip)) return null;
    const index = word ? Number(word.dataset.i) : null;
    const clip = docRef.current.clips.find((c) => c.media === media);
    const at = index !== null ? (clip?.words[index]?.out ?? null) : null;
    return { media, index, chip: chip?.dataset.chip ?? null, at };
  };

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const tc = e.target instanceof Element ? e.target.closest<HTMLElement>(".tr-tc[data-at]") : null;
    if (tc) {
      e.preventDefault();
      playback.seek(Number(tc.dataset.at));
      playback.play();
      boxRef.current?.focus({ preventScroll: true });
      return;
    }
    const h = hit(e.target);
    if (!h) return;
    e.preventDefault();
    boxRef.current?.focus({ preventScroll: true });
    handsOff.current = performance.now();
    if (h.chip) {
      setSel({ kind: "chip", media: h.media, key: h.chip });
      const chip = describeSelection(docRef.current, { kind: "chip", media: h.media, key: h.chip })?.chip;
      if (chip?.at != null) playback.seek(chip.at);
      return;
    }
    if (h.index === null) return;
    if (e.shiftKey && sel?.kind === "words" && sel.media === h.media) {
      setSel({ ...sel, focus: h.index });
    } else {
      setSel({ kind: "words", media: h.media, anchor: h.index, focus: h.index });
      if (h.at !== null) playback.seek(h.at);
    }
    drag.current = h.media;
  };

  const onContextMenu = (e: MouseEvent<HTMLDivElement>) => {
    const h = hit(e.target);
    if (!h) return;
    e.preventDefault();
    boxRef.current?.focus({ preventScroll: true });
    let next = sel;
    if (h.chip) {
      next = { kind: "chip", media: h.media, key: h.chip };
    } else if (h.index !== null) {
      const index = h.index;
      const inside = sel?.kind === "words" && sel.media === h.media && index >= Math.min(sel.anchor, sel.focus) && index <= Math.max(sel.anchor, sel.focus);
      if (!inside) next = { kind: "words", media: h.media, anchor: index, focus: index };
    }
    if (next !== sel) setSel(next);
    openMenu(next, { x: e.clientX, y: e.clientY });
  };

  const onPointerOver = (e: PointerEvent<HTMLDivElement>) => {
    const changed = e.target instanceof Element ? (e.target.closest<HTMLElement>("[data-change]")?.dataset.change ?? null) : null;
    hoverChange(changed);
    if (drag.current && e.buttons === 1) {
      const h = hit(e.target);
      if (h && h.index !== null && h.media === drag.current) setSel((s) => (s?.kind === "words" && s.media === h.media ? { ...s, focus: h.index ?? s.focus } : s));
    }
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget || e.altKey || e.ctrlKey || e.metaKey) return;
    if (isMenuKey(e)) {
      e.preventDefault();
      openMenu(sel, elementOf(sel));
      return;
    }
    const d = docRef.current;
    switch (e.key) {
      case "ArrowLeft":
      case "ArrowRight":
        e.preventDefault();
        choose(moveSelection(d, sel, e.key === "ArrowRight" ? 1 : -1, e.shiftKey));
        return;
      case "ArrowUp":
      case "ArrowDown":
        e.preventDefault();
        choose(moveParagraph(d, sel, e.key === "ArrowDown" ? 1 : -1));
        return;
      case "Backspace":
      case "Delete":
        // Scoped to the transcript: these never reach the timeline's Delete.
        e.preventDefault();
        cut();
        return;
      case "F2":
        e.preventDefault();
        spell();
        return;
      case "Enter":
        if (info?.at != null) {
          e.preventDefault();
          playback.seek(info.at);
        }
        return;
      case "Escape":
        if (sel) {
          e.preventDefault();
          setSel(null);
        }
        return;
    }
  };

  const selected = (p: DocParagraph): [number, number] => {
    if (sel?.kind !== "words" || sel.media !== p.media) return [-1, -1];
    const lo = Math.max(Math.min(sel.anchor, sel.focus), p.first);
    const hi = Math.min(Math.max(sel.anchor, sel.focus), p.last);
    return lo > hi ? [-1, -1] : [lo, hi];
  };
  const chipIn = (p: DocParagraph): string | null => (info?.chip && info.chip.media === p.media && info.chip.lo >= p.first - 0.5 && info.chip.lo <= p.last + 0.5 ? info.chip.key : null);
  const multi = doc.clips.length > 1;
  const tcChars = useMemo(() => Math.max(4, ...doc.clips.flatMap((c) => c.paragraphs.map((p) => (p.at === null ? 0 : clockShort(p.at).length)))), [doc]);

  const meta = info
    ? info.chip
      ? info.chip.waiting
        ? `Pause, ${seconds(info.seconds)}, waiting in Changes`
        : `Cut, ${seconds(info.seconds)}${info.chip.at === null ? "" : ` at ${clockShort(info.chip.at)}`}`
      : `${plural(info.words, "word")}, ${seconds(info.seconds)}`
    : "";
  const quote = info ? (info.quote ? `“${info.quote}”` : "A pause") : "";

  return (
    <>
      <style ref={styleRef} />
      <CommentMarks doc={doc} />
      <div
        ref={boxRef}
        className="tr-doc scroll"
        style={{ "--tc-chars": tcChars } as CSSProperties}
        tabIndex={0}
        role="application"
        aria-roledescription="transcript"
        aria-label="Transcript. Arrow keys select words, Shift extends the selection, Backspace cuts it, F2 edits one word, Enter moves the playhead there."
        onKeyDown={onKeyDown}
        onPointerDown={onPointerDown}
        onContextMenu={onContextMenu}
        onDoubleClick={(e) => {
          if (hit(e.target)?.index != null) spell();
        }}
        onPointerOver={onPointerOver}
        onPointerLeave={() => hoverChange(null)}
        onWheel={() => {
          handsOff.current = performance.now();
        }}
      >
        {doc.clips.map((c) => (
          <section key={c.media} className="tr-clip" aria-label={c.name}>
            {(multi || !c.inEdit) && (
              <h3 className="tr tr-clip-name">
                <span className="tr-tc" aria-hidden="true" />
                <span>
                  <span className="truncate">{c.name}</span>
                  {!c.inEdit && <span className="tr-clip-tag">Left out of the edit</span>}
                </span>
              </h3>
            )}
            {c.paragraphs.map((p) => {
              const [lo, hi] = selected(p);
              return <Paragraph key={p.key} p={p} lo={lo} hi={hi} chip={chipIn(p)} inEdit={c.inEdit} />;
            })}
          </section>
        ))}
      </div>
      {info && spellingWord && (
        <div className="tr-selbar">
          <SpellForm key={spellingWord.id} word={spellingWord} onDone={spelled} />
        </div>
      )}
      {info && !spellingWord && (
        <div className="tr-selbar">
          <p className="tr-quote">{quote}</p>
          <div className="tr-selrow">
            <span className="tr-selmeta">{meta}</span>
            <Button variant="ghost" onClick={() => ask()}>
              Ask the agent
            </Button>
            {word && (
              <Button variant="ghost" keys="F2" onClick={() => spell()}>
                Edit word
              </Button>
            )}
            {captionItems.length > 0 && <CaptionsButton items={captionItems} />}
            {info.restorable && (
              <Button variant={info.cuttable ? "default" : "primary"} onClick={() => restore()}>
                Bring back
              </Button>
            )}
            {info.cuttable && (
              <Button variant="primary" keys="Backspace" onClick={() => cut()}>
                Cut
                <kbd aria-hidden="true">⌫</kbd>
              </Button>
            )}
          </div>
        </div>
      )}
      <div className="sr-only" role="status">
        {info ? `Selected ${quote}, ${meta}` : ""}
      </div>
    </>
  );
}
