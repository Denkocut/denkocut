// SPDX-License-Identifier: AGPL-3.0-only
// Captions are made from the transcript's words, so fixing a word there fixes
// its caption until you type a caption yourself.

import { useEffect, useRef, type ReactNode } from "react";
import { useApp } from "../../state/store";
import { BOX_COLOR, BOX_TEXT_COLOR, type CaptionSettings, type CaptionStyle } from "../../engine/timeline";
import { plural } from "../../lib/format";
import { EmptyState, PanelHeader } from "../../ui/bits";
import { Segmented, Slider, SwitchRow, type Option } from "../../ui/controls";
import { usePreviewShape } from "../../player/shape";
import { previewCaptions, updateCaptions, useCaptionLettering, useCaptionSettings } from "./actions";
import { useBroll } from "../broll/actions";
import { placeKey } from "./logic";
import { CaptionList } from "./CaptionList";
import "../../styles/captions.css";

const STYLES: readonly Option<CaptionStyle>[] = [
  { value: "outline", label: "Outline" },
  { value: "shadow", label: "Shadow" },
  { value: "boxed", label: "Boxed" },
  { value: "highlight", label: "Highlight" },
  { value: "keywords", label: "Key words" },
];
/** The coloured word shows what the style does. */
const SAMPLE_WORDS: Record<CaptionStyle, [string, string]> = {
  outline: ["Aa", "bc"],
  shadow: ["Aa", "bc"],
  boxed: ["Aa", "bc"],
  highlight: ["Aa ", "bc"],
  keywords: ["Aa ", "42"],
};
const POSITIONS: readonly Option<CaptionSettings["position"]>[] = [
  { value: "under-face", label: "Under face" },
  { value: "top", label: "Top" },
  { value: "bottom", label: "Bottom" },
];
const FONTS: readonly Option<CaptionSettings["font"]>[] = [
  { value: "default", label: "Default" },
  { value: "brand", label: "Brand" },
];
const LINES: readonly Option<"0" | "1" | "2">[] = [
  { value: "0", label: "Auto" },
  { value: "1", label: "1 line" },
  { value: "2", label: "2 lines" },
];
const LINE_VALUE = { 0: "0", 1: "1", 2: "2" } as const;
const LINE_COUNT = { "0": 0, "1": 1, "2": 2 } as const;
const CASES: readonly Option<CaptionSettings["case"]>[] = [
  { value: "spoken", label: "As spoken" },
  { value: "upper", label: "UPPERCASE" },
];
const COLORS: readonly Option<CaptionSettings["highlight_color"]>[] = [
  { value: "yellow", label: "Yellow" },
  { value: "white", label: "White" },
  { value: "green", label: "Green" },
  { value: "cyan", label: "Cyan" },
];

type Swatch = { value: string; label: string; shown?: string };
const BOX_COLORS: readonly Swatch[] = [
  { value: BOX_COLOR, label: "See-through black" },
  { value: "#000000", label: "Black" },
  { value: "#ffffff", label: "White" },
  { value: "#ffd400", label: "Yellow" },
];
const TEXT_COLORS: readonly Swatch[] = [
  { value: BOX_TEXT_COLOR, label: "White" },
  { value: "#000000", label: "Black" },
  { value: "#ffd400", label: "Yellow" },
];
/** Marked words: "" is the brand kit's first colour, or yellow without one. */
function emphasisColors(accent: string | null): Swatch[] {
  const auto: Swatch = accent ? { value: "", label: "Brand color", shown: accent } : { value: "", label: "Yellow", shown: "#ffd400" };
  const rest = [
    { value: "#ffd400", label: "Yellow" },
    { value: "#3ddc84", label: "Green" },
    { value: "#22d3ee", label: "Cyan" },
  ].filter((c) => c.value !== auto.shown?.toLowerCase());
  return [auto, ...rest];
}

type ColorField = "box_color" | "box_text_color" | "emphasis_color";

/** The system picker takes "#rrggbb"; a brand kit may give "#rgb", and transparency is dropped. */
function pickerValue(color: string): string {
  const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(color);
  if (short) return `#${short[1]}${short[1]}${short[2]}${short[2]}${short[3]}${short[3]}`;
  return /^#[0-9a-f]{6}/i.test(color) ? color.slice(0, 7) : "#ffd400";
}

function ColorRow({ label, field, value, presets }: { label: string; field: ColorField; value: string; presets: readonly Swatch[] }) {
  const picker = useRef<HTMLInputElement>(null);
  const custom = !presets.some((p) => p.value === value);
  const set = (color: string): Partial<CaptionSettings> => ({ [field]: color });
  // The picker reports each colour passed over (shown in the preview), then the one chosen when it closes (saved).
  useEffect(() => {
    const el = picker.current;
    if (!el) return;
    const save = () => void updateCaptions({ [field]: el.value });
    el.addEventListener("change", save);
    return () => el.removeEventListener("change", save);
  }, [field]);
  const shown = presets.find((p) => p.value === value)?.shown ?? value;
  return (
    <Ctl label={label}>
      <div className="cap-swatches" role="group" aria-label={`${label} color`}>
        {presets.map((c) => (
          <button
            key={c.value}
            type="button"
            className="cap-swatch"
            aria-label={c.label}
            aria-pressed={c.value === value}
            data-tip={c.label}
            style={{ ["--sw" as string]: c.shown ?? c.value }}
            onClick={() => c.value !== value && void updateCaptions(set(c.value))}
          />
        ))}
        <input
          ref={picker}
          type="color"
          className="cap-swatch cap-swatch-custom"
          aria-label={`Other ${label.toLowerCase()} color`}
          data-tip="Other color"
          data-on={custom || undefined}
          value={pickerValue(shown)}
          onChange={(e) => previewCaptions(set(e.target.value))}
        />
      </div>
    </Ctl>
  );
}

function StyleTiles({ s, accent }: { s: CaptionSettings; accent: string | null }) {
  // A tile sets the whole look: the older highlight setting, which lit words on any style, goes off with it.
  const pick = (style: CaptionStyle) => void updateCaptions(s.highlight_word ? { style, highlight_word: false } : { style });
  return (
    <>
      <div className="group-label" id="cap-style-label">
        Style
      </div>
      <div
        className="cap-styles"
        role="group"
        aria-labelledby="cap-style-label"
        style={{ ["--cap-hl" as string]: `var(--cap-${s.highlight_color})`, ["--cap-em" as string]: s.emphasis_color || accent || "#ffd400" }}
      >
        {STYLES.map((t) => (
          <button key={t.value} type="button" className="cap-style" aria-pressed={t.value === s.style} onClick={() => t.value !== s.style && pick(t.value)}>
            <span className={`cap-sample cs-${t.value}`} aria-hidden="true">
              <span className="cap-line">
                {SAMPLE_WORDS[t.value][0]}
                <span className="cw">{SAMPLE_WORDS[t.value][1]}</span>
              </span>
            </span>
            {t.label}
          </button>
        ))}
      </div>
    </>
  );
}

/** The control carries the same name for screen readers. */
function Ctl({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="cap-ctl">
      <span className="cap-ctl-label" aria-hidden="true">
        {label}
      </span>
      {children}
    </div>
  );
}

function Settings({ s }: { s: CaptionSettings }) {
  // The engine's size, so a release that changed nothing makes no change.
  const savedSize = useApp((st) => st.timeline?.captions_settings?.size ?? 100);
  // Words are marked for emphasis somewhere, or the style picks them: their colour can be chosen.
  const marked = useApp((st) => st.timeline?.captions.cues.some((c) => (c.emphasis?.length ?? 0) > 0) ?? false) || s.style === "keywords";
  const kit = useBroll((st) => st.brandKit);
  const { accent } = useCaptionLettering(s.font);
  // Dragged in the preview: no position is chosen on this shape until one is picked again.
  const shape = usePreviewShape();
  const key = placeKey(shape);
  const placed = s[key] > 0;
  const vertical = key === "place_vertical";
  return (
    <div className="cap-settings">
      <StyleTiles s={s} accent={accent} />
      {s.style === "boxed" && (
        <>
          <ColorRow label="Box" field="box_color" value={s.box_color} presets={BOX_COLORS} />
          <ColorRow label="Text" field="box_text_color" value={s.box_text_color} presets={TEXT_COLORS} />
        </>
      )}
      <Ctl label="Position">
        <Segmented label="Position" options={POSITIONS} value={placed ? null : s.position} onChange={(position) => void updateCaptions(placed ? { position, [key]: 0 } : { position })} />
      </Ctl>
      {placed ? (
        <p className="cap-hint">Placed by dragging the caption in the preview.</p>
      ) : (
        s.position === "under-face" && !vertical && <p className="cap-hint">On {shape === "1x1" ? "1:1" : "16:9"} video, at the bottom.</p>
      )}
      {(kit?.font || s.font === "brand") && (
        <Ctl label="Font">
          <Segmented label="Font" options={FONTS} value={s.font} onChange={(font) => void updateCaptions({ font })} />
        </Ctl>
      )}
      <Ctl label="Lines">
        <Segmented label="Lines" options={LINES} value={LINE_VALUE[s.lines]} onChange={(v) => void updateCaptions({ lines: LINE_COUNT[v] })} />
      </Ctl>
      <Ctl label="Case">
        <Segmented label="Case" options={CASES} value={s.case} onChange={(c) => void updateCaptions({ case: c })} />
      </Ctl>
      <Slider
        label="Size"
        value={s.size}
        min={50}
        max={200}
        step={5}
        defaultValue={100}
        format={(v) => `${v}%`}
        onChange={(size) => previewCaptions({ size })}
        onCommit={(size) => {
          if (size !== savedSize) void updateCaptions({ size });
        }}
      />
      {marked && <ColorRow label="Key words" field="emphasis_color" value={s.emphasis_color} presets={emphasisColors(accent)} />}
      {(s.style === "highlight" || s.highlight_word) && (
        <Ctl label="Highlight">
          <div className="cap-swatches" role="group" aria-label="Highlight color">
            {COLORS.map((c) => (
              <button
                key={c.value}
                type="button"
                className="cap-swatch"
                aria-label={c.label}
                aria-pressed={c.value === s.highlight_color}
                data-tip={c.label}
                style={{ ["--sw" as string]: `var(--cap-${c.value})` }}
                onClick={() => c.value !== s.highlight_color && void updateCaptions({ highlight_color: c.value })}
              />
            ))}
          </div>
        </Ctl>
      )}
    </div>
  );
}

export function CaptionsPanel() {
  const settings = useCaptionSettings();
  const cues = useApp((s) => s.timeline?.captions.cues);
  if (!settings) {
    return (
      <>
        <PanelHeader id="side-panel-title" title="Captions" />
        <div className="panel-body scroll">
          <EmptyState title="No project open" text="Open a folder of clips, and the words people say in it become captions." />
        </div>
      </>
    );
  }
  const edited = cues?.filter((c) => c.edited).length ?? 0;
  const sub = settings.enabled && settings.horizontal && cues ? [plural(cues.length, "caption"), edited > 0 ? `${edited} edited` : ""].filter(Boolean).join(", ") : undefined;
  return (
    <>
      <PanelHeader id="side-panel-title" title="Captions" sub={sub} />
      <div className="panel-body scroll">
        <SwitchRow label="Show captions" sub="Burned into exports and saved as an SRT file" checked={settings.enabled} onChange={(enabled) => void updateCaptions({ enabled })} />
        {settings.enabled && <SwitchRow label="On 16:9 video" sub="9:16 video always shows them" checked={settings.horizontal} onChange={(horizontal) => void updateCaptions({ horizontal })} />}
        <Settings s={settings} />
        <CaptionList settings={settings} />
      </div>
    </>
  );
}
