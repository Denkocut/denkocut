// SPDX-License-Identifier: AGPL-3.0-only

import { memo, useEffect, useMemo, useState, type ComponentType, type ReactNode } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useShallow } from "zustand/react/shallow";
import type { TimelineV2 } from "../../engine/timeline";
import { inTauri } from "../../lib/bridge";
import { baseName } from "../../lib/format";
import { setTrack } from "../../state/edits";
import { sameClip } from "../../state/multiSelect";
import { pieceOf } from "../../state/selection";
import { useApp } from "../../state/store";
import { Button, Tool } from "../../ui/Button";
import { EmptyState, PanelHeader } from "../../ui/bits";
import { Field, Segmented, Slider, SwitchRow, type Option } from "../../ui/controls";
import { Icon } from "../../ui/Icon";
import { useChanges } from "../changes/store";
import { commit, copyGrade, drag, pasteGrade, previewMatch, proposeMatch, resetGrade, settle, useColor, type ErrorPlace } from "./actions";
import { Curve } from "./Curve";
import {
  applyPatch,
  changedSections,
  describeMatch,
  gradeClips,
  isNeutral,
  lookChips,
  LOOKS,
  pictureClips,
  RANGES,
  SCALARS,
  targetText,
  waitingGrade,
  whyUngradeable,
  WHEELS,
  type Channel,
  type Grade,
  type GradeClip,
  type GradePatch,
  type Look,
  type LutInput,
  type Range,
  type ScalarKey,
  type SectionId,
  type SkinTone,
  type Space,
} from "./model";
import { Wheel } from "./Wheel";
import "../../styles/color.css";

const MINUS = "−";
const signed = (v: number, unit = "") => {
  const n = Math.round(v);
  return `${n > 0 ? "+" : n < 0 ? MINUS : ""}${Math.abs(n)}${unit}`;
};
const stops = (v: number) => {
  const n = Math.round(v * 100) / 100;
  return `${n > 0 ? "+" : n < 0 ? MINUS : ""}${Math.abs(n)} ${Math.abs(n) === 1 ? "stop" : "stops"}`;
};
const plain = (v: number) => String(Math.round(v));
const percent = (v: number) => `${Math.round(v)}%`;

const LOOK_NAMES: Record<Look, string> = { none: "None", natural: "Natural", warm: "Warm", cool: "Cool", punchy: "Punchy", muted: "Muted", film: "Film" };
const LOOK_HINTS: Record<Look, string> = {
  none: "As filmed, with only the corrections below.",
  natural: "A gentle clean-up: a little more contrast and color.",
  warm: "Warmer light and skin.",
  cool: "Cooler, bluer light.",
  punchy: "More contrast and richer color.",
  muted: "Softer, quieter color.",
  film: "Lifted blacks and soft film color.",
};
const RANGE_NAMES: Record<Range, string> = {
  reds: "Reds",
  oranges: "Oranges",
  yellows: "Yellows",
  greens: "Greens",
  cyans: "Cyans",
  blues: "Blues",
  purples: "Purples",
  magentas: "Magentas",
};
const CHANNELS: readonly Option<Channel>[] = [
  { value: "luma", label: "Brightness" },
  { value: "red", label: "Red" },
  { value: "green", label: "Green" },
  { value: "blue", label: "Blue" },
];
const SPACE_GROUPS: { label: string; options: [Space, string][] }[] = [
  { label: "Standard", options: [["rec709", "Standard (Rec.709)"]] },
  {
    label: "Camera log",
    options: [
      ["slog3", "Sony S-Log3"],
      ["vlog", "Panasonic V-Log"],
      ["clog3", "Canon C-Log3"],
      ["logc3", "ARRI LogC3"],
      ["flog", "Fujifilm F-Log"],
    ],
  },
  {
    label: "HDR",
    options: [
      ["hlg", "HDR (HLG)"],
      ["pq", "HDR (PQ)"],
    ],
  },
];

function unchanged(clips: GradeClip[], patch: GradePatch): boolean {
  return clips.every((c) => JSON.stringify(applyPatch(c.grade, patch)) === JSON.stringify(c.grade));
}

function release(clips: GradeClip[], patch: GradePatch, place: ErrorPlace) {
  if (unchanged(clips, patch)) settle();
  else void commit(clips, patch, place);
}

function PlaceError({ place }: { place: ErrorPlace }) {
  const error = useColor((s) => (s.error?.place === place ? s.error.text : null));
  return error ? (
    <p className="co-error" role="alert">
      {error}
    </p>
  ) : null;
}

function Section({ id, title, changed, children }: { id: SectionId; title: string; changed: boolean; children: ReactNode }) {
  const open = useColor((s) => s.open[id]);
  return (
    <section className="co-sec">
      <h3 className="co-sec-h">
        <button
          type="button"
          className="co-sec-btn"
          aria-expanded={open}
          aria-controls={`co-${id}`}
          onClick={() => useColor.setState((s) => ({ open: { ...s.open, [id]: !s.open[id] } }))}
        >
          <Icon name="chevronRight" className={open ? "chev open" : "chev"} />
          <span className="co-sec-title">{title}</span>
          {changed && (
            <>
              <span className="co-dot" aria-hidden="true" />
              <span className="sr-only">, changed</span>
            </>
          )}
        </button>
      </h3>
      {open && (
        <div className="co-sec-body" id={`co-${id}`}>
          {children}
          <PlaceError place={id} />
        </div>
      )}
    </section>
  );
}

/** The clips disagree on this value, and it isn't being dragged: the control says "Mixed". */
function mixed<T>(clips: GradeClip[], shown: T, of: (g: Grade) => T): boolean {
  return shown === of(clips[0]!.grade) && clips.some((c) => of(c.grade) !== shown);
}

function GradeSlider({ k, label, g, clips, place, format = signed, step = 1 }: { k: ScalarKey; label: string; g: Grade; clips: GradeClip[]; place: ErrorPlace; format?: (v: number) => string; step?: number }) {
  const spec = SCALARS[k];
  const cls = ["co-slider", spec.min < 0 ? "co-bi" : "", k === "temperature" ? "co-temp" : k === "tint" ? "co-tint" : "", g[k] !== spec.neutral ? "changed" : ""];
  const valueText = mixed(clips, g[k], (x) => x[k]) ? () => "Mixed" : format;
  return (
    <Slider
      className={cls.filter(Boolean).join(" ")}
      label={label}
      value={g[k]}
      min={spec.min}
      max={spec.max}
      step={step}
      defaultValue={spec.neutral}
      format={valueText}
      onChange={(v) => drag(clips, { [k]: v })}
      onCommit={(v) => release(clips, { [k]: v }, place)}
    />
  );
}

function LookSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  const several = mixed(clips, g.look, (x) => x.look);
  return (
    <Section id="look" title="Look" changed={changed}>
      <fieldset className="co-looks">
        <legend className="sr-only">Look</legend>
        {LOOKS.map((l) => {
          const chips = lookChips(l);
          return (
            <label key={l} className={!several && g.look === l ? "co-look on" : "co-look"}>
              <input type="radio" className="sr-only" name="co-look" value={l} checked={!several && g.look === l} onChange={() => release(clips, { look: l }, "look")} />
              <span
                className="co-lsw"
                aria-hidden="true"
                style={{ background: `linear-gradient(to right, ${chips.map((c, i) => `${c} ${i * 25}% ${(i + 1) * 25}%`).join(", ")})` }}
              />
              <span className="co-look-name">{LOOK_NAMES[l]}</span>
            </label>
          );
        })}
      </fieldset>
      <p className="co-hint">{several ? "These clips have different looks. Pick one for all of them." : LOOK_HINTS[g.look]}</p>
      {(g.look !== "none" || g.look_strength !== 100) && <GradeSlider k="look_strength" label="Strength of the look" g={g} clips={clips} place="look" format={percent} />}
      <GradeSlider k="intensity" label="Strength of the whole grade" g={g} clips={clips} place="look" format={percent} />
    </Section>
  );
}

const MORE_BASIC: [ScalarKey, string][] = [
  ["tint", "Tint"],
  ["highlights", "Highlights"],
  ["shadows", "Shadows"],
  ["whites", "Whites"],
  ["blacks", "Blacks"],
  ["vibrance", "Vibrance"],
];

function BasicSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  const more = useColor((s) => s.more);
  const moreChanged = MORE_BASIC.filter(([k]) => g[k] !== SCALARS[k].neutral).length;
  return (
    <Section id="basic" title="Basic correction" changed={changed}>
      <GradeSlider k="exposure" label="Exposure" g={g} clips={clips} place="basic" format={stops} step={0.05} />
      <GradeSlider k="contrast" label="Contrast" g={g} clips={clips} place="basic" />
      <GradeSlider k="saturation" label="Saturation" g={g} clips={clips} place="basic" />
      <GradeSlider k="temperature" label="Temperature" g={g} clips={clips} place="basic" />
      <button type="button" className="co-disc" aria-expanded={more} aria-controls="co-more" onClick={() => useColor.setState({ more: !more })}>
        <Icon name="chevronRight" className={more ? "chev open" : "chev"} />
        <span className="co-disc-label">More</span>
        <span className="co-v">{moreChanged ? `${moreChanged} changed` : "Tint, light and vibrance"}</span>
      </button>
      {more && (
        <div id="co-more">
          {MORE_BASIC.map(([k, label]) => (
            <GradeSlider key={k} k={k} label={label} g={g} clips={clips} place="basic" />
          ))}
        </div>
      )}
    </Section>
  );
}

function WheelsSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  return (
    <Section id="wheels" title="Color wheels" changed={changed}>
      <div className="co-wheels">
        {WHEELS.map((w) => (
          <Wheel
            key={w}
            label={w === "shadows" ? "Shadows" : w === "midtones" ? "Midtones" : "Highlights"}
            puck={g.wheels[w]}
            onDrag={(p) => drag(clips, { wheels: { [w]: p } })}
            onCommit={(p) => release(clips, { wheels: { [w]: p } }, "wheels")}
          />
        ))}
      </div>
      <p className="co-hint">Drag a dot to tint that range; the slider under it sets its brightness. Arrow keys move a focused dot, and double-click or Delete puts it back.</p>
    </Section>
  );
}

function CurvesSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  const channel = useColor((s) => s.channel);
  return (
    <Section id="curves" title="Curves" changed={changed}>
      <Segmented className="co-seg" label="Curve" options={CHANNELS} value={channel} onChange={(c) => useColor.setState({ channel: c })} />
      <Curve
        key={channel}
        channel={channel}
        points={g.curves[channel]}
        onDrag={(p) => drag(clips, { curves: { [channel]: p } })}
        onCommit={(p) => release(clips, { curves: { [channel]: p } }, "curves")}
      />
      <p className="co-hint">Click to add a point and drag it. Double-click a point to take it out.</p>
    </Section>
  );
}

function HslSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  const range = useColor((s) => s.range);
  const shift = g.hsl[range];
  const set = (key: "h" | "s" | "l", v: number): GradePatch => ({ hsl: { [range]: { ...shift, [key]: v } } });
  const row = (key: "h" | "s" | "l", label: string, min: number, max: number, format: (v: number) => string) => (
    <Slider
      className={["co-slider", "co-bi", shift[key] !== 0 ? "changed" : ""].filter(Boolean).join(" ")}
      label={label}
      value={shift[key]}
      min={min}
      max={max}
      defaultValue={0}
      format={format}
      onChange={(v) => drag(clips, set(key, v))}
      onCommit={(v) => release(clips, set(key, v), "hsl")}
    />
  );
  return (
    <Section id="hsl" title="Hue, saturation and luminance" changed={changed}>
      <fieldset className="co-ranges">
        <legend className="sr-only">Color range</legend>
        {RANGES.map((r) => {
          const moved = g.hsl[r].h !== 0 || g.hsl[r].s !== 0 || g.hsl[r].l !== 0;
          return (
            <label key={r} className={`co-hsw ${r}${range === r ? " on" : ""}`} data-tip={RANGE_NAMES[r]}>
              <input type="radio" className="sr-only" name="co-range" value={r} checked={range === r} onChange={() => useColor.setState({ range: r })} aria-label={`${RANGE_NAMES[r]}${moved ? ", changed" : ""}`} />
              {moved && <span className="co-hdot" aria-hidden="true" />}
            </label>
          );
        })}
      </fieldset>
      <p className="co-sub">{RANGE_NAMES[range]}</p>
      {row("h", "Hue", -30, 30, (v) => signed(v, "°"))}
      {row("s", "Saturation", -100, 100, signed)}
      {row("l", "Luminance", -100, 100, signed)}
    </Section>
  );
}

function SkinSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  const skin = g.skin;
  const set = (key: keyof SkinTone, v: number): GradePatch => ({ skin: { ...skin, [key]: v } });
  const row = (key: keyof SkinTone, label: string, min: number, max: number, step: number, format: (v: number) => string) => (
    <Slider
      className={["co-slider", "co-bi", skin[key] !== 0 ? "changed" : ""].filter(Boolean).join(" ")}
      label={label}
      value={skin[key]}
      min={min}
      max={max}
      step={step}
      defaultValue={0}
      format={mixed(clips, skin[key], (x) => x.skin[key]) ? () => "Mixed" : format}
      onChange={(v) => drag(clips, set(key, v))}
      onCommit={(v) => release(clips, set(key, v), "skin")}
    />
  );
  return (
    <Section id="skin" title="Skin tones" changed={changed}>
      <SwitchRow label="Protect skin tones" checked={g.skin_protect} onChange={(on) => release(clips, { skin_protect: on }, "skin")} />
      <p className="co-hint">Keeps skin out of color changes and the look; brightness and contrast still apply.</p>
      <p className="co-sub">Change skin alone</p>
      {row("exposure", "Brightness", -2, 2, 0.05, stops)}
      {row("saturation", "Saturation", -100, 100, 1, signed)}
      {row("hue", "Hue", -30, 30, 1, (v) => (Math.round(v) === 0 ? "0°" : `${signed(v, "°")} ${v < 0 ? "redder" : "yellower"}`))}
      <p className="co-hint">To even out skin between takes, use Match takes below.</p>
      <p className="co-sub">Face and background</p>
      <GradeSlider k="face_exposure" label="Face" g={g} clips={clips} place="skin" format={stops} step={0.05} />
      <GradeSlider k="background_exposure" label="Background" g={g} clips={clips} place="skin" format={stops} step={0.05} />
      {!clips.some((c) => c.face) && <p className="co-hint">Works where a face was found. None was found in {clips.length === 1 ? "this clip" : "these clips"}.</p>}
    </Section>
  );
}

function DetailSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  const vig = g.vignette;
  const vrow = (key: "amount" | "feather" | "roundness", label: string, neutral: number) => (
    <Slider
      className={["co-slider", vig[key] !== neutral ? "changed" : ""].filter(Boolean).join(" ")}
      label={label}
      value={vig[key]}
      min={0}
      max={100}
      defaultValue={neutral}
      format={plain}
      onChange={(v) => drag(clips, { vignette: { ...vig, [key]: v } })}
      onCommit={(v) => release(clips, { vignette: { ...vig, [key]: v } }, "detail")}
    />
  );
  return (
    <Section id="detail" title="Detail and finish" changed={changed}>
      <p className="co-sub">Vignette</p>
      {vrow("amount", "Amount", 0)}
      {vrow("feather", "Softness", 50)}
      {vrow("roundness", "Roundness", 50)}
      <p className="co-sub">Detail</p>
      <GradeSlider k="denoise" label="Noise reduction" g={g} clips={clips} place="detail" format={plain} />
      <GradeSlider k="clarity" label="Clarity" g={g} clips={clips} place="detail" format={plain} />
      <GradeSlider k="sharpen" label="Sharpen" g={g} clips={clips} place="detail" format={plain} />
      <GradeSlider k="grain" label="Film grain" g={g} clips={clips} place="detail" format={plain} />
      <p className="co-hint">The preview doesn't show noise reduction or clarity; the export does.</p>
      <p className="co-sub">Film</p>
      <GradeSlider k="density" label="Color density" g={g} clips={clips} place="detail" format={plain} />
      <GradeSlider k="fade" label="Faded film" g={g} clips={clips} place="detail" format={plain} />
      <SwitchRow label="Ease highlights into white" checked={g.rolloff} onChange={(on) => release(clips, { rolloff: on }, "detail")} />
    </Section>
  );
}

/** The browser preview has no file dialog, so there a path is typed. */
function LutRow({ g, clips }: { g: Grade; clips: GradeClip[] }) {
  const [typing, setTyping] = useState(false);
  const [path, setPath] = useState("");
  const choose = async () => {
    if (!inTauri) {
      setTyping(true);
      return;
    }
    const picked = await openDialog({ title: "Choose a LUT", multiple: false, directory: false, filters: [{ name: "LUT (.cube)", extensions: ["cube"] }] });
    if (typeof picked === "string") release(clips, { lut: picked }, "footage");
  };
  return (
    <>
      <div className="co-lut">
        <span className="co-l">LUT</span>
        <span className="co-lut-name" data-tip={g.lut ?? undefined}>
          {g.lut ? baseName(g.lut) : "None"}
        </span>
        <Button variant="ghost" onClick={() => void choose()}>
          {g.lut ? "Change…" : "Choose a .cube file…"}
        </Button>
        {g.lut && (
          <Button variant="ghost" onClick={() => release(clips, { lut: null }, "footage")}>
            Remove
          </Button>
        )}
      </div>
      {typing && (
        <form
          className="co-lut-path"
          onSubmit={(e) => {
            e.preventDefault();
            if (path.trim()) release(clips, { lut: path.trim() }, "footage");
            setTyping(false);
          }}
        >
          <Field label="Path to a .cube file" value={path} onChange={(e) => setPath(e.target.value)} placeholder="D:\luts\look.cube" autoFocus spellCheck={false} />
          <Button type="submit">Use this LUT</Button>
        </form>
      )}
    </>
  );
}

function FootageSection({ g, clips, changed }: { g: Grade; clips: GradeClip[]; changed: boolean }) {
  return (
    <Section id="footage" title="Footage" changed={changed}>
      <div className="co-select">
        <label htmlFor="co-space">Filmed as</label>
        <select id="co-space" className="field-select small" value={g.color_space} onChange={(e) => release(clips, { color_space: e.target.value as Space }, "footage")}>
          {SPACE_GROUPS.map((group) => (
            <optgroup key={group.label} label={group.label}>
              {group.options.map(([v, label]) => (
                <option key={v} value={v}>
                  {label}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </div>
      <p className="co-hint">Log and HDR footage looks flat until it's converted. Pick the camera's profile and DenkoCut converts it to standard color first.</p>
      <LutRow g={g} clips={clips} />
      {g.lut && (
        <div className="co-select">
          <label htmlFor="co-lut-input">LUT made for</label>
          <select id="co-lut-input" className="field-select small" value={g.lut_input} onChange={(e) => release(clips, { lut_input: e.target.value as LutInput }, "footage")}>
            <option value="rec709">Standard video, after correction</option>
            <option value="camera">The camera's log, as recorded</option>
          </select>
        </div>
      )}
    </Section>
  );
}

type SectionProps = { g: Grade; clips: GradeClip[]; changed: boolean };

/** So a drag redraws the one section it's in rather than the whole panel. */
function bySlice(C: ComponentType<SectionProps>, slice: (g: Grade) => unknown[]) {
  return memo(C, (a, b) => {
    const [x, y] = [slice(a.g), slice(b.g)];
    return a.clips === b.clips && a.changed === b.changed && x.every((v, i) => v === y[i]);
  });
}

const Look = bySlice(LookSection, (g) => [g.look, g.intensity, g.look_strength]);
const Basic = bySlice(BasicSection, (g) => (["exposure", "contrast", "saturation", "temperature", "tint", "highlights", "shadows", "whites", "blacks", "vibrance"] as const).map((k) => g[k]));
const Wheels = bySlice(WheelsSection, (g) => WHEELS.map((w) => g.wheels[w]));
const Curves = bySlice(CurvesSection, (g) => [g.curves.luma, g.curves.red, g.curves.green, g.curves.blue]);
const Hsl = bySlice(HslSection, (g) => RANGES.map((r) => g.hsl[r]));
const Skin = bySlice(SkinSection, (g) => [g.skin_protect, g.skin, g.face_exposure, g.background_exposure]);
const Detail = bySlice(DetailSection, (g) => [g.vignette, g.denoise, g.clarity, g.sharpen, g.grain, g.density, g.fade, g.rolloff]);
const Footage = bySlice(FootageSection, (g) => [g.color_space, g.lut, g.lut_input]);

function MatchSection({ clips }: { clips: GradeClip[] }) {
  const status = useApp((s) => s.status);
  const { matchTo, preview, proposed, missing } = useColor(useShallow((s) => ({ matchTo: s.matchTo, preview: s.preview, proposed: s.proposed, missing: s.missing.includes("match") })));
  const takes = useMemo(() => (status?.clips ?? []).filter((c) => c.kind === "video" && c.in_edit), [status]);
  const fallback = takes.find((t) => t.id === clips[0]?.media)?.id ?? takes[0]?.id ?? null;
  const to = matchTo && takes.some((t) => t.id === matchTo) ? matchTo : fallback;
  const name = (id: string) => {
    const c = takes.find((t) => t.id === id);
    return c ? baseName(c.file).replace(/\.[^.]+$/, "") : id;
  };
  if (missing) {
    return (
      <section className="co-match" aria-labelledby="co-match-h">
        <h3 id="co-match-h">Match takes</h3>
        <p className="co-hint">Needs a newer engine. Update DenkoCut to match takes to each other.</p>
      </section>
    );
  }
  return (
    <section className="co-match" aria-labelledby="co-match-h">
      <h3 id="co-match-h">Match takes</h3>
      {takes.length < 2 || !to ? (
        <p className="co-hint">Matching needs two or more takes in the edit.</p>
      ) : (
        <>
          <p className="co-hint">Grades every other take in the edit to look like the one you pick, skin tones included.</p>
          <div className="co-select">
            <label htmlFor="co-match-to">Look like</label>
            <select id="co-match-to" className="field-select small" value={to} onChange={(e) => useColor.setState({ matchTo: e.target.value, preview: null, proposed: null })}>
              {takes.map((t) => (
                <option key={t.id} value={t.id}>
                  {name(t.id)}
                </option>
              ))}
            </select>
          </div>
          {preview && preview.to === to ? (
            <div className="co-match-preview">
              <p className="co-sub">What would change</p>
              <ul className="co-match-list">
                {preview.corrections.length === 0 && <li>Every take already matches {name(to)}.</li>}
                {preview.corrections.map((c) => (
                  <li key={c.media}>
                    <span className="co-match-take">{name(c.media)}</span>
                    <span className="co-match-what">{describeMatch(c.values)}</span>
                  </li>
                ))}
              </ul>
              <div className="co-actions">
                <Button variant="primary" disabled={preview.corrections.length === 0 ? "Nothing to match" : false} onClick={() => void proposeMatch(to, `Matched every take to ${name(to)}.`)}>
                  Match all takes to {name(to)}
                </Button>
                <Button variant="ghost" onClick={() => useColor.setState({ preview: null })}>
                  Cancel
                </Button>
              </div>
            </div>
          ) : (
            <Button className="co-wide" onClick={() => void previewMatch(to)}>
              Preview the match
            </Button>
          )}
          {proposed !== null && (
            <div className="co-proposed" role="status">
              <p>Proposed. It waits in Changes for you to apply or reject.</p>
              <Button onClick={() => useApp.getState().setView({ tab: "changes" })}>Open Changes</Button>
            </div>
          )}
        </>
      )}
      <PlaceError place="match" />
    </section>
  );
}

function TargetBar({ timeline, clips }: { timeline: TimelineV2; clips: GradeClip[] }) {
  const { copied, justCopied } = useColor(useShallow((s) => ({ copied: s.copied, justCopied: s.justCopied })));
  const selected = useApp((s) => s.selected);
  const track = selected?.kind === "track" ? timeline.tracks.find((t) => t.id === selected.id)?.name : undefined;
  const text = targetText(clips, track);
  const all = useMemo(() => pictureClips(timeline), [timeline]);
  const index = clips.length > 0 ? all.findIndex((s) => sameClip(s, selected)) : -1;
  const step = (d: number) => {
    const next = index < 0 ? all[0] : all[index + d];
    if (next) useApp.setState({ selected: next, selectedMore: [] });
  };
  const readOnly = clips.some((c) => c.locked || c.waiting);
  return (
    <div className="co-target">
      <div className="co-target-row">
        <span className="co-target-text" aria-live="polite">
          <span className="sr-only">Grading </span>
          <span className="co-target-name">{text.name}</span>
          {text.meta && <span className="co-target-meta">{text.meta}</span>}
        </span>
        <Tool label="Grade the previous clip" icon="chevronLeft" variant="ghost" disabled={index === 0 ? "This is the first clip" : index < 0} onClick={() => step(-1)} />
        <Tool label="Grade the next clip" icon="chevronRight" variant="ghost" disabled={all.length === 0 || index >= all.length - 1 ? "This is the last clip" : false} onClick={() => step(1)} />
      </div>
      {clips.length > 0 && (
        <div className="co-target-actions">
          <Button disabled={clips.length > 1 ? "Pick one clip to copy from" : false} onClick={() => copyGrade(clips[0]!)}>
            {justCopied ? "Copied" : "Copy grade"}
          </Button>
          <Button disabled={!copied ? "Copy a clip's grade first" : readOnly ? "These clips can't change right now" : false} onClick={() => void pasteGrade(clips)}>
            Paste grade
          </Button>
        </div>
      )}
      {selected && <p className="co-target-hint">Click clips on the timeline to choose what you grade. Shift-click adds more; click a track's name for every clip on it.</p>}
      <PlaceError place="clip" />
    </div>
  );
}

function ReadOnly({ clips, timeline }: { clips: GradeClip[]; timeline: TimelineV2 }) {
  if (clips.some((c) => c.waiting)) {
    return (
      <div className="co-notice">
        <p>{clips.length > 1 ? "One of these clips waits" : "This clip waits"} for review. Apply or reject it in Changes, then grade it here.</p>
        <Button onClick={() => useApp.getState().setView({ tab: "changes" })}>Open Changes</Button>
      </div>
    );
  }
  const locked = timeline.tracks.filter((t) => t.locked && clips.some((c) => c.locked && c.track === t.name));
  const names = locked.map((t) => (t.id === "v1" ? "The main video" : t.name));
  return (
    <div className="co-notice">
      <p>{names.length === 1 ? `${names[0]} is locked` : `${names.join(" and ")} are locked`}, so {clips.length > 1 ? "these clips" : "this clip"} can't change.</p>
      <Button icon="unlock" onClick={() => locked.forEach((t) => void setTrack(t.id, { locked: false }))}>
        {locked.length === 1 ? (locked[0]!.id === "v1" ? "Unlock the main video" : `Unlock ${locked[0]!.name}`) : "Unlock them"}
      </Button>
    </div>
  );
}

function Waiting({ id }: { id: string }) {
  return (
    <div className="co-notice">
      <p>A color change for this take waits for review. Grading here goes on top of what's applied now.</p>
      <Button
        onClick={() => {
          useApp.getState().setView({ tab: "changes" });
          useChanges.setState({ selected: id, focus: id });
        }}
      >
        Review it in Changes
      </Button>
    </div>
  );
}

const NOTHING: Record<"nothing" | "sound" | "gap" | "other", string> = {
  nothing: "Pick a video clip or a still on the timeline to grade it.",
  sound: "Sounds have no picture to grade. Pick a video clip or a still.",
  gap: "A gap is black, so there's nothing to grade. Pick a video clip.",
  other: "Pick a video clip or a still on the timeline to grade it.",
};

function Grading({ clips, timeline }: { clips: GradeClip[]; timeline: TimelineV2 }) {
  const key = clips.map((c) => c.key).join("|");
  const draft = useColor((s) => (s.draftFor === key ? s.draft : null));
  const waiting = useChanges((s) => waitingGrade(s.proposals, clips[0]!.media));
  const g = useMemo(() => applyPatch(clips[0]!.grade, draft), [clips, draft]);
  const changed = changedSections(g);
  const readOnly = clips.some((c) => c.locked || c.waiting);
  const props = { g, clips };
  return (
    <>
      {readOnly && <ReadOnly clips={clips} timeline={timeline} />}
      {!readOnly && waiting && <Waiting id={waiting} />}
      <fieldset className="co-fields" disabled={readOnly}>
        <Look {...props} changed={changed.look} />
        <Basic {...props} changed={changed.basic} />
        <Wheels {...props} changed={changed.wheels} />
        <Curves {...props} changed={changed.curves} />
        <Hsl {...props} changed={changed.hsl} />
        <Skin {...props} changed={changed.skin} />
        <Detail {...props} changed={changed.detail} />
        <Footage {...props} changed={changed.footage} />
      </fieldset>
    </>
  );
}

export function ColorPanel() {
  const { timeline, selected, selectedMore } = useApp(useShallow((s) => ({ timeline: s.timeline, selected: s.selected, selectedMore: s.selectedMore })));
  const missing = useColor((s) => s.missing.includes("grade"));
  const clips = useMemo(() => (timeline ? gradeClips(timeline, [selected, ...selectedMore]) : []), [timeline, selected, selectedMore]);
  const [resetting, setResetting] = useState(false);

  const hasTimeline = timeline !== null;
  useEffect(() => {
    const { timeline: tl, selected: sel } = useApp.getState();
    const first = tl?.segments.find((s) => s.kind !== "gap");
    if (tl && !sel && first) useApp.setState({ selected: pieceOf(first) });
  }, [hasTimeline]);
  // A preview left by a drag never outlives the panel.
  useEffect(() => () => settle(), []);

  const header = (action?: ReactNode) => <PanelHeader id="side-panel-title" title="Color" action={action} />;
  if (!timeline) {
    return (
      <>
        {header()}
        <div className="panel-body scroll">
          <EmptyState title="No project open" text="Open a folder of clips, then pick a clip on the timeline to grade it." />
        </div>
      </>
    );
  }
  const graded = clips.some((c) => c.graded || !isNeutral(c.grade));
  const supports = !missing && (timeline.segments.some((s) => s.graded !== undefined) || timeline.tracks.some((t) => t.items.some((i) => i.graded !== undefined)));
  const empty = timeline.segments.length === 0 && timeline.tracks.every((t) => t.items.length === 0);
  const resetOff = clips.length === 0 ? true : clips.some((c) => c.locked || c.waiting) ? "These clips can't change right now" : !graded ? (clips.length > 1 ? "These clips play as filmed" : "This clip plays as filmed") : resetting;
  return (
    <>
      {header(
        supports ? (
          <Button
            variant="ghost"
            disabled={resetOff}
            onClick={() => {
              setResetting(true);
              void resetGrade(clips).finally(() => setResetting(false));
            }}
          >
            Reset grade
          </Button>
        ) : undefined,
      )}
      <div className="panel-body scroll co-body">
        {empty ? (
          <EmptyState title="Nothing to grade yet" text="Add clips in Media." />
        ) : !supports ? (
          <>
            <p className="co-note">Needs a newer engine. Update DenkoCut to grade clips here.</p>
            <MatchSection clips={clips} />
          </>
        ) : (
          <>
            <TargetBar timeline={timeline} clips={clips} />
            {clips.length > 0 ? <Grading key={clips.map((c) => c.key).join("|")} clips={clips} timeline={timeline} /> : <p className="co-note">{NOTHING[whyUngradeable(timeline, selected)]}</p>}
            <MatchSection clips={clips} />
          </>
        )}
      </div>
    </>
  );
}
