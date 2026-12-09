// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useShallow } from "zustand/react/shallow";
import type { TimelineV2 } from "../../engine/timeline";
import { clockShort, seconds } from "../../lib/format";
import { DEFAULTS, isIdentity, keyAt, keysFor, valueAt, type Blend, type TransformProp } from "../../player/transform";
import { previewLook } from "../../player/clipTransforms";
import { setTrack } from "../../state/edits";
import { movePlayhead } from "../../state/playback";
import { useApp } from "../../state/store";
import { Button, Tool } from "../../ui/Button";
import { EmptyState, PanelHeader } from "../../ui/bits";
import { ChoiceChips, Segmented, Slider, SwitchRow, type Option } from "../../ui/controls";
import { Icon } from "../../ui/Icon";
import {
  addFreeze,
  changeTrack,
  drag,
  resetClip,
  setAudioCut,
  setBlend,
  setCrossfade,
  setLook,
  setSound,
  setSpeed,
  setTransition,
  settle,
  toggleKey,
  useInspector,
  type Section,
  type SpeedSettings,
} from "./actions";
import { cutSides, inspectedClip, keyTime, lengthText, nearestCut, playedLength, realCuts, shared, trackClips, transitionKind, type InspectedClip, type TransitionKind } from "./model";
import "../../styles/inspector.css";

const MINUS = "−";
const decibels = (v: number) => `${v > 0 ? "+" : v < 0 ? MINUS : ""}${Math.abs(v).toFixed(1)} dB`;
const signed = (v: number, unit: string) => `${v > 0 ? "+" : v < 0 ? MINUS : ""}${Math.abs(Math.round(v))}${unit}`;
const percent = (v: number) => `${Math.round(v)}%`;

interface PropSpec {
  prop: TransformProp;
  label: string;
  min: number;
  max: number;
  format: (v: number) => string;
}

const MOVES: PropSpec[] = [
  { prop: "x", label: "Position X", min: -100, max: 100, format: (v) => signed(v, "%") },
  { prop: "y", label: "Position Y", min: -100, max: 100, format: (v) => signed(v, "%") },
  { prop: "scale", label: "Scale", min: 1, max: 400, format: percent },
  { prop: "rotation", label: "Rotation", min: -360, max: 360, format: (v) => signed(v, "°") },
  { prop: "opacity", label: "Opacity", min: 0, max: 100, format: percent },
];

const CROPS: PropSpec[] = [
  { prop: "crop_left", label: "Left", min: 0, max: 50, format: percent },
  { prop: "crop_right", label: "Right", min: 0, max: 50, format: percent },
  { prop: "crop_top", label: "Top", min: 0, max: 50, format: percent },
  { prop: "crop_bottom", label: "Bottom", min: 0, max: 50, format: percent },
];

const BLEND_LABELS: Record<Blend, string> = {
  normal: "Normal",
  multiply: "Multiply",
  screen: "Screen",
  overlay: "Overlay",
  "soft-light": "Soft light",
  add: "Add",
  difference: "Difference",
};

const SPEEDS: readonly Option<string>[] = [
  { value: "25", label: "0.25×" },
  { value: "50", label: "0.5×" },
  { value: "100", label: "Normal" },
  { value: "150", label: "1.5×" },
  { value: "200", label: "2×" },
];

const TRANSITIONS: readonly Option<TransitionKind>[] = [
  { value: "none", label: "None" },
  { value: "dissolve", label: "Dissolve" },
  { value: "black", label: "Dip to black" },
  { value: "white", label: "Dip to white" },
  { value: "wipe", label: "Wipe" },
  { value: "push", label: "Push" },
];

const LENGTHS: readonly Option<string>[] = [
  { value: "0.25", label: "0.25 s" },
  { value: "0.5", label: "0.5 s" },
  { value: "1", label: "1 s" },
];

const SOUNDS: readonly Option<"straight" | "j" | "l">[] = [
  { value: "straight", label: "Straight cut" },
  { value: "j", label: "J cut" },
  { value: "l", label: "L cut" },
];

function Sec({ id, title, aside, children }: { id: string; title: ReactNode; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className="in-sec" aria-labelledby={id}>
      <div className="in-h">
        <h3 id={id}>{title}</h3>
        {aside}
      </div>
      {children}
    </section>
  );
}

function SectionError({ section }: { section: Section }) {
  const error = useInspector((s) => (s.error?.section === section ? s.error.text : null));
  return error ? (
    <p className="in-error" role="alert">
      {error}
    </p>
  ) : null;
}

function NeedsEngine({ text }: { text: string }) {
  return <p className="in-note">Needs a newer engine. {text}</p>;
}

function ReadOnly({ clip }: { clip: InspectedClip }) {
  if (clip.waiting) {
    return (
      <div className="in-notice">
        <p>This clip waits for review. Apply or reject it in Changes, then adjust it here.</p>
        <Button onClick={() => useApp.getState().setView({ tab: "changes" })}>Open Changes</Button>
      </div>
    );
  }
  const tracks = clip.main ? ["v1", "a1"] : [clip.track.id];
  return (
    <div className="in-notice">
      <p>{clip.main ? "The main video is locked" : `${clip.track.name} is locked`}, so this clip can't change.</p>
      <Button
        icon="unlock"
        onClick={() => {
          const tl = useApp.getState().timeline;
          for (const id of tracks) if (tl?.tracks.find((t) => t.id === id)?.locked) void setTrack(id, { locked: false });
        }}
      >
        {clip.main ? "Unlock the main video" : `Unlock ${clip.track.name}`}
      </Button>
    </div>
  );
}

function TransformSection({ clip, at, tolerance, inside }: { clip: InspectedClip; at: number; tolerance: number; inside: boolean }) {
  const { draft, cropOpen, missing } = useInspector(useShallow((s) => ({ draft: s.draftFor === clip.key ? s.draft : null, cropOpen: s.cropOpen, missing: s.missing.includes("transform") })));
  const look = clip.look;
  const keyCount = look.keyframes.reduce((n, k) => n + Object.keys(k.values).length, 0);
  if (!clip.supports.transform || missing) {
    return (
      <Sec id="in-tf-h" title="Transform">
        <NeedsEngine text="Update DenkoCut to move, scale, rotate and crop clips." />
      </Sec>
    );
  }
  const row = (spec: PropSpec, keyed: boolean) => {
    const saved = valueAt(look, spec.prop, at);
    const value = draft?.[spec.prop] ?? saved;
    const keys = keysFor(look, spec.prop);
    const here = keyAt(look, spec.prop, at, tolerance);
    const commit = (v: number) => {
      if (Math.abs(v - saved) < 1e-6) settle(spec.prop);
      else void setLook(clip.target, spec.prop, v, keys.length ? at : undefined);
    };
    const name = spec.label.toLowerCase();
    return (
      <Slider
        key={spec.prop}
        className={["in-slider", Math.abs(value - DEFAULTS[spec.prop]) > 1e-6 ? "changed" : ""].filter(Boolean).join(" ")}
        label={spec.label}
        value={value}
        min={spec.min}
        max={spec.max}
        defaultValue={DEFAULTS[spec.prop]}
        format={spec.format}
        onChange={(v) => drag(clip.key, spec.prop, v, { key: clip.key, prop: spec.prop })}
        onCommit={commit}
        trailing={
          keyed ? (
            <button
              type="button"
              className={["kfbtn", keys.length ? "has" : "", here ? "at" : ""].filter(Boolean).join(" ")}
              aria-pressed={Boolean(here)}
              aria-label={`Keyframe for ${name}${keys.length ? `, ${keys.length} so far` : ""}`}
              data-tip={here ? "Remove this keyframe" : inside ? "Add a keyframe at the playhead" : "Add a keyframe at the clip's nearest edge"}
              onClick={() => void toggleKey(clip.target, spec.prop, here ? here.at : at, saved, Boolean(here))}
            >
              <Icon name="keyframe" />
            </button>
          ) : undefined
        }
      />
    );
  };
  const cropped = CROPS.filter((c) => (draft?.[c.prop] ?? valueAt(look, c.prop, at)) > 0).length;
  return (
    <Sec id="in-tf-h" title="Transform" aside={<span className="in-hint">{keyCount ? (keyCount === 1 ? "1 keyframe" : `${keyCount} keyframes`) : "Press ◆ to animate"}</span>}>
      {!inside && keyCount > 0 && <p className="in-note">The playhead is outside this clip, so keyframes go at its nearest edge.</p>}
      {MOVES.map((m) => row(m, true))}
      <button type="button" className="in-disc" aria-expanded={cropOpen} aria-controls="in-crop" onClick={() => useInspector.setState({ cropOpen: !cropOpen })}>
        <Icon name="chevronRight" className={cropOpen ? "chev open" : "chev"} />
        <span className="in-disc-label">Crop</span>
        <span className="in-v">{cropped ? (cropped === 1 ? "1 side" : `${cropped} sides`) : "None"}</span>
      </button>
      {cropOpen && (
        <div className="in-crop" id="in-crop">
          {CROPS.map((c) => row(c, false))}
        </div>
      )}
      {!clip.main && (
        <div className="in-sel">
          <label htmlFor="in-blend">Blend mode</label>
          <select id="in-blend" className="field-select small" value={look.blend} onChange={(e) => void setBlend(clip.target, clip.key, e.target.value as Blend)}>
            {(Object.keys(BLEND_LABELS) as Blend[]).map((b) => (
              <option key={b} value={b}>
                {BLEND_LABELS[b]}
              </option>
            ))}
          </select>
        </div>
      )}
      <SectionError section="transform" />
    </Sec>
  );
}

function SpeedSection({ clip, playhead }: { clip: InspectedClip; playhead: number }) {
  const { draft, ripple, missingFreeze, missingSpeed } = useInspector(
    useShallow((s) => ({ draft: s.draftFor === clip.key ? s.draft : null, ripple: s.ripple, missingFreeze: s.missing.includes("freeze"), missingSpeed: s.missing.includes("speed") })),
  );
  const current: SpeedSettings = { percent: clip.ramp?.from ?? clip.percent, rampTo: clip.ramp?.to ?? null, reverse: clip.reverse, smooth: clip.smooth, keepPitch: clip.keepPitch };
  const shown = { percent: draft?.percent ?? current.percent, rampTo: current.rampTo === null ? null : (draft?.ramp_to ?? current.rampTo) };
  const length = draft && ("percent" in draft || "ramp_to" in draft) ? playedLength(clip.footage, shown.percent, shown.rampTo) : clip.end - clip.start;
  const change = (next: Partial<SpeedSettings>, control?: string) => void setSpeed(clip.target, { ...current, ...next }, control);
  const commit = (control: "percent" | "ramp_to", v: number) => {
    const saved = control === "percent" ? current.percent : current.rampTo;
    if (saved !== null && Math.abs(v - saved) < 1e-6) settle(control);
    else change(control === "percent" ? { percent: v } : { rampTo: v }, control);
  };
  const ramped = current.rampTo !== null;
  const inside = playhead >= clip.start && playhead < clip.end;
  const preset = !ramped && SPEEDS.some((o) => Number(o.value) === Math.round(current.percent)) ? String(Math.round(current.percent)) : "";
  if (missingSpeed) {
    return (
      <Sec id="in-sp-h" title="Speed">
        <NeedsEngine text="Update DenkoCut to change a clip's speed here." />
      </Sec>
    );
  }
  return (
    <Sec id="in-sp-h" title="Speed" aside={<span className="in-hint in-num">{lengthText(clip.footage, length)}</span>}>
      <Segmented className="in-seg" label="Speed" options={SPEEDS} value={preset} onChange={(v) => change({ percent: Number(v), rampTo: null })} />
      {ramped ? (
        <div className="in-ramp">
          <Slider label="Starts at" value={shown.percent} min={10} max={400} step={5} defaultValue={100} format={percent} onChange={(v) => drag(clip.key, "percent", v)} onCommit={(v) => commit("percent", v)} />
          <Slider label="Ends at" value={shown.rampTo ?? 100} min={10} max={400} step={5} defaultValue={100} format={percent} onChange={(v) => drag(clip.key, "ramp_to", v)} onCommit={(v) => commit("ramp_to", v)} />
        </div>
      ) : (
        <Slider label="Exact speed" value={shown.percent} min={10} max={400} step={5} defaultValue={100} format={percent} onChange={(v) => drag(clip.key, "percent", v)} onCommit={(v) => commit("percent", v)} />
      )}
      {clip.supports.speedExtras ? (
        <>
          <SwitchRow label="Speed ramp" sub="Change speed gradually across the clip" checked={ramped} onChange={(on) => change({ rampTo: on ? (current.percent > 50 ? 50 : 100) : null })} />
          <SwitchRow label="Play backwards" checked={current.reverse} onChange={(reverse) => change({ reverse })} />
          {clip.picture && <SwitchRow label="Smooth slow motion" checked={current.smooth} onChange={(smooth) => change({ smooth })} />}
          {clip.sound && <SwitchRow label={clip.picture ? "Keep voice pitch" : "Keep pitch"} checked={current.keepPitch} onChange={(keepPitch) => change({ keepPitch })} />}
        </>
      ) : (
        <NeedsEngine text="Update DenkoCut for speed ramps, playing backwards and smooth slow motion." />
      )}
      <SwitchRow label="Move later clips" sub="Keeps the clips after this one right behind it" checked={ripple} onChange={(on) => useInspector.setState({ ripple: on })} />
      {clip.main &&
        (missingFreeze ? (
          <NeedsEngine text="Update DenkoCut to add freeze frames." />
        ) : (
          <Button className="in-btn" disabled={inside ? false : "Move the playhead into this clip first"} onClick={() => void addFreeze(playhead)}>
            Add a 2 s freeze frame at the playhead
          </Button>
        ))}
      <SectionError section="speed" />
    </Sec>
  );
}

function CutSection({ timeline, playhead, locked }: { timeline: TimelineV2; playhead: number; locked: boolean }) {
  const selected = useApp((s) => s.selected);
  const { draft, draftFor, missing } = useInspector(useShallow((s) => ({ draft: s.draft, draftFor: s.draftFor, missing: s.missing })));
  const cuts = useMemo(() => realCuts(timeline), [timeline]);
  // A selected transition is that cut; otherwise the cut nearest the playhead.
  const picked = selected?.kind === "transition" ? cuts.findIndex((c) => Math.abs(c.at - selected.at) < 0.05) : -1;
  const index = picked >= 0 ? picked : nearestCut(cuts, playhead);
  const cut = index >= 0 ? cuts[index] : null;
  const go = (i: number) => {
    const c = cuts[i];
    if (c) movePlayhead(c.at);
  };
  const crossfade = timeline.audio_settings?.crossfade_frames ?? null;
  const hasAudio = timeline.audio_settings !== undefined && !missing.includes("audio");
  const nav = (
    <span className="in-nav">
      <Tool label="Previous cut" icon="chevronLeft" variant="ghost" disabled={index <= 0 ? "No cut before this one" : false} onClick={() => go(index - 1)} />
      <Tool label="Next cut" icon="chevronRight" variant="ghost" disabled={index < 0 || index >= cuts.length - 1 ? "No cut after this one" : false} onClick={() => go(index + 1)} />
    </span>
  );
  if (!cut) {
    return (
      <Sec id="in-cut-h" title="No cuts yet">
        {hasAudio && <Crossfade frames={crossfade} />}
      </Sec>
    );
  }
  const sides = cutSides(timeline, cut.at);
  const kind = transitionKind(cut);
  const duration = cut.transition?.duration ?? 0.5;
  const sound = cut.audio?.kind ?? "straight";
  const owner = `cut@${cut.at}`;
  const lead = (draftFor === owner ? draft.audio_seconds : undefined) ?? (cut.audio?.seconds || 0.5);
  const leadText = (v: number) => `${Number(v.toFixed(2))} s`;
  return (
    <Sec id="in-cut-h" title={`Cut at ${clockShort(cut.at)}`} aside={nav}>
      <p className="in-p">
        {sides.before} to {sides.after}. {picked >= 0 ? "The selected transition." : "The cut nearest the playhead."}
      </p>
      <fieldset className="in-fields" disabled={locked}>
        <div className="in-field">
          <ChoiceChips label="Transition" options={TRANSITIONS} value={kind} onChange={(k) => void setTransition(cut.at, k, duration)} />
        </div>
        {kind !== "none" && (
          <div className="in-field">
            <span className="in-l" id="in-trd-l">
              Length
            </span>
            <Segmented
              className="in-seg"
              label="Transition length"
              options={LENGTHS}
              value={LENGTHS.find((o) => Math.abs(Number(o.value) - duration) < 0.01)?.value ?? ""}
              onChange={(v) => void setTransition(cut.at, kind, Number(v))}
            />
          </div>
        )}
        {hasAudio ? (
          <>
            <div className="in-field">
              <span className="in-l">Sound at the cut</span>
              <Segmented className="in-seg" label="Sound at the cut" options={SOUNDS} value={sound} onChange={(k) => void setAudioCut(cut.at, k, k === "straight" ? 0 : lead)} />
            </div>
            {sound !== "straight" && (
              <Slider
                label={sound === "l" ? "Sound carries on for" : "Sound starts early by"}
                value={lead}
                min={0.1}
                max={1.5}
                step={0.05}
                defaultValue={0.5}
                format={leadText}
                onChange={(v) => drag(owner, "audio_seconds", v)}
                onCommit={(v) => (Math.abs(v - (cut.audio?.seconds ?? 0)) < 1e-6 ? settle("audio_seconds") : void setAudioCut(cut.at, sound, v))}
              />
            )}
            <p className="in-p in-hint">
              {sound === "j"
                ? "You hear the next clip before you see it."
                : sound === "l"
                  ? "You keep hearing this clip after the picture changes."
                  : "J and L cuts let the sound lead or trail the picture."}
            </p>
          </>
        ) : (
          <NeedsEngine text="Update DenkoCut for J and L cuts and sound crossfades." />
        )}
        <SectionError section="cut" />
      </fieldset>
      {hasAudio && <Crossfade frames={crossfade} />}
    </Sec>
  );
}

function Crossfade({ frames }: { frames: number | null }) {
  const on = (frames ?? 0) > 0;
  return (
    <SwitchRow
      label="Crossfade the sound at every cut"
      sub={`${on ? frames : 2} frames. Stops clicks where the transcript was cut`}
      checked={on}
      onChange={(next) => void setCrossfade(next ? 2 : null)}
    />
  );
}

const fadeText = (v: number) => (v === 0 ? "Off" : seconds(v));

function SoundSection({ clip, mix }: { clip: InspectedClip; mix: NonNullable<InspectedClip["mix"]> }) {
  const draft = useInspector((s) => (s.draftFor === clip.key ? s.draft : null));
  // Fades longer than the sound are shared out by the engine; past half its length the slider would only say so.
  const longest = Math.max(0.1, Math.min(10, Math.floor(((clip.end - clip.start) / 2) * 10) / 10));
  const row = (control: string, label: string, saved: number, spec: { min: number; max: number; step: number; neutral: number; format: (v: number) => string }, input: string, text: string) => (
    <Slider
      className={Math.abs(saved - spec.neutral) > 1e-6 ? "in-slider changed" : "in-slider"}
      label={label}
      value={draft?.[control] ?? saved}
      min={spec.min}
      max={spec.max}
      step={spec.step}
      defaultValue={spec.neutral}
      format={spec.format}
      onChange={(v) => drag(clip.key, control, v)}
      onCommit={(v) => (Math.abs(v - saved) < 1e-6 ? settle(control) : void setSound(clip.target, { [input]: v }, text, control))}
    />
  );
  return (
    <Sec id="in-snd-h" title="Sound">
      {row("db", "Volume", mix.db, { min: -60, max: 12, step: 0.5, neutral: 0, format: decibels }, "db", "Changing the volume")}
      {row("fade_in", "Fade in", Math.min(mix.fadeIn, longest), { min: 0, max: longest, step: 0.1, neutral: 0, format: fadeText }, "fade_in", "Changing the fade in")}
      {row("fade_out", "Fade out", Math.min(mix.fadeOut, longest), { min: 0, max: longest, step: 0.1, neutral: 0, format: fadeText }, "fade_out", "Changing the fade out")}
      <SwitchRow
        label="Dip under speech"
        sub="Music drops while the main video's words play"
        checked={mix.dip}
        onChange={(on) => void setSound(clip.target, { duck: on ? -12 : 0 }, on ? "Dipping under speech" : "Stopping the dip")}
      />
      <SectionError section="sound" />
    </Sec>
  );
}

function ClipSections({ clip, timeline, playhead }: { clip: InspectedClip; timeline: TimelineV2; playhead: number }) {
  const readOnly = clip.locked || clip.waiting;
  const at = keyTime(clip, playhead, timeline.fps);
  const inside = playhead >= clip.start && playhead < clip.end;
  return (
    <>
      {readOnly && <ReadOnly clip={clip} />}
      <fieldset className="in-fields" disabled={readOnly}>
        {clip.picture && <TransformSection clip={clip} at={at} tolerance={0.5 / timeline.fps + 1e-3} inside={inside} />}
        {clip.mix && <SoundSection clip={clip} mix={clip.mix} />}
        {clip.timed && <SpeedSection clip={clip} playhead={playhead} />}
      </fieldset>
      <SectionError section="clip" />
    </>
  );
}

const VOICES: readonly Option<"off" | "noise" | "voice">[] = [
  { value: "off", label: "As recorded" },
  { value: "noise", label: "Remove noise" },
  { value: "voice", label: "Isolate voice" },
];

const MIXED = () => "Mixed";

/** Every clip on a picked track at once. Each control runs one command with `--track`: one change that Ctrl+Z undoes. */
function TrackSections({ timeline, id }: { timeline: TimelineV2; id: string }) {
  const track = timeline.tracks.find((t) => t.id === id);
  const voices = useApp((s) => s.status?.clips);
  const { draft, cropOpen, ripple } = useInspector(useShallow((s) => ({ draft: s.draftFor === `track:${id}` ? s.draft : null, cropOpen: s.cropOpen, ripple: s.ripple })));
  const clips = useMemo(() => trackClips(timeline, id), [timeline, id]);
  const cuts = useMemo(() => realCuts(timeline), [timeline]);
  if (!track) return null;
  const main = id === "v1" || id === "a1";
  const name = main ? "The main video" : track.name;
  if (clips.length === 0) return <p className="in-empty">Nothing on {track.name} yet.</p>;

  const owner = `track:${id}`;
  const locked = main ? timeline.tracks.some((t) => (t.id === "v1" || t.id === "a1") && t.locked) : track.locked;
  const pictures = clips.filter((c) => c.picture && (id === "v1" || !main));
  const timed = id === "a1" ? [] : clips.filter((c) => c.timed);
  // The main video's sound is A1's; a placed track's, its sounds (overlays play their picture only).
  const sounds = id === "a1" ? timeline.segments.filter((s) => s.kind === "piece" && s.has_audio) : id === "v1" ? [] : track.items.filter((i) => i.media_kind === "audio");
  const change = (command: string, input: Record<string, unknown>, label: string, section: Section, control?: string) => void changeTrack(command, id, input, label, section, control);

  const slider = (key: string, label: string, values: number[], spec: { min: number; max: number; step?: number; neutral: number; format: (v: number) => string }, run: (v: number) => void) => {
    const same = shared(values);
    const moving = draft?.[key];
    return (
      <Slider
        key={key}
        className={["in-slider", same !== null && Math.abs(same - spec.neutral) > 1e-6 ? "changed" : ""].filter(Boolean).join(" ")}
        label={label}
        value={moving ?? same ?? spec.neutral}
        min={spec.min}
        max={spec.max}
        step={spec.step}
        defaultValue={spec.neutral}
        format={same === null && moving === undefined ? MIXED : spec.format}
        onChange={(v) => drag(owner, key, v)}
        onCommit={(v) => (same !== null && Math.abs(v - same) < 1e-6 ? settle(key) : run(v))}
      />
    );
  };
  const transformRow = (spec: PropSpec) =>
    slider(spec.prop, spec.label, pictures.map((c) => c.look.base[spec.prop]), { ...spec, neutral: DEFAULTS[spec.prop] }, (v) =>
      change("transform", { [spec.prop]: v }, "Changing every clip", "transform", spec.prop),
    );
  const keyed = pictures.some((c) => c.look.keyframes.length > 0);
  const blend = shared(pictures.map((c) => c.look.blend));
  const speed = shared(timed.map((c) => (c.ramp ? null : Math.round(c.percent))));
  const kind = shared(cuts.map(transitionKind));
  const length = shared(cuts.map((c) => c.transition?.duration ?? 0.5)) ?? 0.5;
  const cleanup = shared([...new Set(sounds.map((s) => s.media_id))].map((m) => voices?.find((c) => c.id === m)?.voice ?? "off"));
  const dips = shared(track.items.filter((i) => i.media_kind === "audio").map((i) => i.duck_db < 0));

  return (
    <>
      {locked && (
        <div className="in-notice">
          <p>{name} is locked, so its clips can't change.</p>
          <Button icon="unlock" onClick={() => (main ? ["v1", "a1"] : [id]).forEach((t) => void setTrack(t, { locked: false }))}>
            {main ? "Unlock the main video" : `Unlock ${track.name}`}
          </Button>
        </div>
      )}
      <fieldset className="in-fields" disabled={locked}>
        {pictures.length > 0 && (
          <Sec id="in-tf-h" title="Transform">
            {keyed && <p className="in-note">Clips with keyframes keep them. Change those in each clip.</p>}
            {MOVES.map(transformRow)}
            <button type="button" className="in-disc" aria-expanded={cropOpen} aria-controls="in-crop" onClick={() => useInspector.setState({ cropOpen: !cropOpen })}>
              <Icon name="chevronRight" className={cropOpen ? "chev open" : "chev"} />
              <span className="in-disc-label">Crop</span>
            </button>
            {cropOpen && (
              <div className="in-crop" id="in-crop">
                {CROPS.map(transformRow)}
              </div>
            )}
            {!main && (
              <div className="in-sel">
                <label htmlFor="in-blend">Blend mode</label>
                <select id="in-blend" className="field-select small" value={blend ?? ""} onChange={(e) => change("transform", { blend: e.target.value }, "Changing the blend mode", "transform")}>
                  {blend === null && (
                    <option value="" disabled>
                      Mixed
                    </option>
                  )}
                  {(Object.keys(BLEND_LABELS) as Blend[]).map((b) => (
                    <option key={b} value={b}>
                      {BLEND_LABELS[b]}
                    </option>
                  ))}
                </select>
              </div>
            )}
            <SectionError section="transform" />
          </Sec>
        )}
        {timed.length > 0 && (
          <Sec id="in-sp-h" title="Speed">
            <Segmented
              className="in-seg"
              label="Speed"
              options={SPEEDS}
              value={speed !== null && SPEEDS.some((o) => Number(o.value) === speed) ? String(speed) : ""}
              onChange={(v) => change("speed", { percent: Number(v), ripple }, "Changing speed", "speed")}
            />
            {/* A ramp is no one speed: NaN never matches, so it reads as Mixed. */}
            {slider("percent", "Exact speed", timed.map((c) => (c.ramp ? Number.NaN : Math.round(c.percent))), { min: 10, max: 400, step: 5, neutral: 100, format: percent }, (v) =>
              change("speed", { percent: v, ripple }, "Changing speed", "speed", "percent"),
            )}
            <SectionError section="speed" />
          </Sec>
        )}
        {sounds.length > 0 && (
          <Sec id="in-snd-h" title="Sound">
            {slider("db", "Volume", sounds.map((s) => s.gain_db ?? 0), { min: -60, max: 12, step: 0.5, neutral: 0, format: decibels }, (v) => change("gain", { db: v }, "Changing the volume", "sound", "db"))}
            <div className="in-field">
              <span className="in-l">Voice</span>
              <Segmented<"off" | "noise" | "voice" | "">
                className="in-seg"
                label="Voice"
                options={VOICES}
                value={cleanup ?? ""}
                onChange={(clean) => change("voice", { clean }, clean === "off" ? "Putting the sound back" : "Cleaning up the voice", "sound")}
              />
            </div>
            {!main && <SwitchRow label="Dip under speech" sub="Music drops while the main video's words play" checked={dips === true} onChange={(on) => change("gain", { duck: on ? -12 : 0 }, on ? "Dipping under speech" : "Stopping the dip", "sound")} />}
            <SectionError section="sound" />
          </Sec>
        )}
        {id === "v1" && cuts.length > 0 && (
          <Sec id="in-cut-h" title="Every cut">
            <div className="in-field">
              <ChoiceChips<TransitionKind | "">
                label="Transition"
                options={TRANSITIONS}
                value={kind ?? ""}
                onChange={(k) => {
                  if (k) change("transition", { kind: k, duration: length, action: k === "none" ? "remove" : "add" }, k === "none" ? "Removing the transitions" : "Changing the transitions", "cut");
                }}
              />
            </div>
            {kind !== null && kind !== "none" && (
              <div className="in-field">
                <span className="in-l">Length</span>
                <Segmented
                  className="in-seg"
                  label="Transition length"
                  options={LENGTHS}
                  value={LENGTHS.find((o) => Math.abs(Number(o.value) - length) < 0.01)?.value ?? ""}
                  onChange={(v) => change("transition", { kind, duration: Number(v) }, "Changing the transitions", "cut")}
                />
              </div>
            )}
            <SectionError section="cut" />
          </Sec>
        )}
      </fieldset>
    </>
  );
}

export function InspectorPanel() {
  const { timeline, selected, playhead } = useApp(useShallow((s) => ({ timeline: s.timeline, selected: s.selected, playhead: s.playhead })));
  const clip = useMemo(() => (timeline ? inspectedClip(timeline, selected) : null), [timeline, selected]);
  const [resetting, setResetting] = useState(false);
  // A preview left by a drag never outlives the panel.
  useEffect(() => () => previewLook(null), []);
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    body.current?.scrollTo({ top: 0 });
  }, [clip?.key]);

  if (!timeline) {
    return (
      <>
        <PanelHeader id="side-panel-title" title="Inspector" />
        <div className="panel-body scroll">
          <EmptyState title="No project open" text="Open a folder of clips, then select a clip on the timeline to change its position, size and speed." />
        </div>
      </>
    );
  }
  const mainLocked = timeline.tracks.some((t) => (t.id === "v1" || t.id === "a1") && t.locked);
  const speedChanged = clip ? clip.timed && (Math.abs(clip.percent - 100) > 1e-6 || clip.ramp !== null || clip.reverse || clip.smooth) : false;
  const lookChanged = clip ? !isIdentity(clip.look) : false;
  const resetOff = !clip ? true : clip.locked || clip.waiting ? "The clip can't change right now" : !lookChanged && !speedChanged ? "The clip plays as filmed" : resetting;
  const picked = selected?.kind === "track" ? timeline.tracks.find((t) => t.id === selected.id) : undefined;
  const count = picked ? trackClips(timeline, picked.id).length : 0;
  const sub = picked
    ? `Every clip on ${picked.name}${count ? `, ${count === 1 ? "1 clip" : `${count} clips`}` : ""}`
    : clip
      ? `${clip.name} on ${clip.track.name}, ${clockShort(clip.start)}, ${seconds(clip.end - clip.start)}`
      : undefined;
  return (
    <>
      <PanelHeader
        id="side-panel-title"
        title="Inspector"
        sub={sub}
        action={
          picked ? undefined : (
          <Button
            variant="ghost"
            disabled={resetOff}
            onClick={() => {
              if (!clip) return;
              setResetting(true);
              void resetClip(clip.target, (clip.start + clip.end) / 2, lookChanged, speedChanged).finally(() => setResetting(false));
            }}
          >
            Reset clip
          </Button>
          )
        }
      />
      <div ref={body} className="panel-body scroll in-body">
        {picked ? (
          <TrackSections key={picked.id} timeline={timeline} id={picked.id} />
        ) : (
          <>
            {clip ? (
              <ClipSections key={clip.key} clip={clip} timeline={timeline} playhead={playhead} />
            ) : (
              <p className="in-empty">Select a clip in the timeline to change its position, size, speed and keyframes, or a track's name to change every clip on it.</p>
            )}
            <CutSection timeline={timeline} playhead={playhead} locked={mainLocked} />
          </>
        )}
      </div>
    </>
  );
}
