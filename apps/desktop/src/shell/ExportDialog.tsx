// SPDX-License-Identifier: AGPL-3.0-only
// Exports are local and free, so there's no price to show.

import { useEffect, useId, useRef, useState } from "react";
import { revealPath } from "../engine";
import { estimateExport, getPresets, runExport, type Encoders, type PresetList } from "../engine/export";
import {
  doneText,
  evenSize,
  exportArgs,
  exportPath,
  fileNames,
  filesText,
  settingsOf,
  sizeOk,
  sizeProblem,
  summary,
  summaryLines,
  tilesOf,
  type Codec,
  type Overrides,
  type Preset,
  type Settings,
} from "../export/plan";
import { useApp } from "../state/store";
import { errorText, task } from "../state/tasks";
import { EmptyState, Spinner } from "../ui/bits";
import { Button } from "../ui/Button";
import { Field, Segmented, SelectField, SwitchRow, type Option } from "../ui/controls";
import { Dialog } from "../ui/Dialog";
import { Icon } from "../ui/Icon";
import { toast } from "../ui/Toast";
import "../styles/export.css";

type Load = { state: "loading" } | { state: "failed"; error: string } | { state: "ready"; list: PresetList };
type Estimate = { state: "idle" } | { state: "estimating" } | { state: "ready"; bytes: number; encoders: Record<string, string> } | { state: "failed"; error: string };

const VIDEO_FORMATS: Option<"mp4" | "mov">[] = [
  { value: "mp4", label: "MP4" },
  { value: "mov", label: "MOV" },
];
const QUALITY: Option<Settings["quality"]>[] = [
  { value: "high", label: "High" },
  { value: "balanced", label: "Balanced" },
  { value: "small", label: "Small file" },
];
const CAPTIONS: Option<Settings["captions"]>[] = [
  { value: "burn", label: "Burn in" },
  { value: "srt", label: "SRT file" },
  { value: "both", label: "Both" },
  { value: "none", label: "None" },
];
const CODEC_LABELS: Record<Codec, string> = { h264: "H.264", h265: "H.265 (HEVC)", prores: "ProRes 422 HQ" };
const SIZES: Record<Exclude<Preset["aspect"], "audio" | "custom">, [number, number][]> = {
  "16x9": [[3840, 2160], [2560, 1440], [1920, 1080], [1280, 720]],
  "9x16": [[2160, 3840], [1440, 2560], [1080, 1920], [720, 1280]],
  "1x1": [[2160, 2160], [1440, 1440], [1080, 1080], [720, 720]],
  "4x5": [[1080, 1350], [864, 1080]],
};
const RATES = [24, 25, 30, 50, 60];
const SAMPLE_RATES: Option<"48000" | "44100">[] = [
  { value: "48000", label: "48 kHz" },
  { value: "44100", label: "44.1 kHz" },
];
const CHANNELS: Option<"2" | "1">[] = [
  { value: "2", label: "Stereo" },
  { value: "1", label: "Mono" },
];
const BITRATES = [320, 256, 192, 128];
/** WAV, and ProRes in MOV, carry uncompressed sound: no bitrate to choose. */
const pcm = (s: Settings) => s.format === "wav" || s.codec === "prores";

/**
 * Each keystroke goes to the settings, so the footer knows when it can't be
 * made; the field shows the size rounded down to even, as made.
 */
function SizeField({ label, value, onChange }: { label: string; value: number; onChange: (pixels: number) => void }) {
  const [draft, setDraft] = useState(String(value));
  const [editing, setEditing] = useState(false);
  const problem = sizeProblem(value);
  return (
    <Field
      label={label}
      value={editing || problem ? draft : String(value)}
      inputMode="numeric"
      autoComplete="off"
      spellCheck={false}
      error={!editing ? problem : null}
      onFocus={() => {
        if (!problem) setDraft(String(value));
        setEditing(true);
      }}
      onChange={(e) => {
        setDraft(e.target.value);
        const text = e.target.value.trim();
        onChange(text === "" ? Number.NaN : Number(text));
      }}
      onBlur={() => {
        setEditing(false);
        if (!problem && evenSize(value) !== value) onChange(evenSize(value));
      }}
    />
  );
}

function codecMissing(codec: Codec, enc: Encoders): string | false {
  if (codec === "h264" && !enc.libx264) return "This FFmpeg can't write H.264";
  if (codec === "h265" && !enc.libx265) return "This FFmpeg can't write H.265";
  if (codec === "prores" && !enc.prores_ks) return "This FFmpeg can't write ProRes";
  return false;
}

/** Why the graphics card can't encode this codec, or false when FFmpeg lists an encoder for it (the dry run says if it doesn't work). */
function noHardware(codec: Codec | null, enc: Encoders): string | false {
  if (codec === "h264" && (enc.h264_nvenc || enc.h264_qsv || enc.h264_amf || enc.h264_videotoolbox)) return false;
  if (codec === "h265" && (enc.hevc_nvenc || enc.hevc_qsv || enc.hevc_amf || enc.hevc_videotoolbox)) return false;
  if (codec === "prores") return "ProRes is always encoded by the processor";
  return "This FFmpeg has no graphics-card encoder for it";
}

const anyHardware = (enc: Encoders) => noHardware("h264", enc) === false || noHardware("h265", enc) === false;


async function startExport(args: ReturnType<typeof exportArgs>): Promise<void> {
  const count = args.preset.length;
  try {
    const done = await task(`Exporting ${filesText(count)}`, () => runExport(args), { rethrow: true });
    if (!done) return;
    const { text, sticky } = doneText(done);
    const first = done.files[0]?.path;
    const failed = !done.checks.passed;
    toast({
      text,
      sticky,
      action: failed ? { label: "Open Changes", run: () => useApp.getState().setView({ tab: "changes" }) } : first ? { label: "Show files", run: () => void revealPath(first) } : undefined,
    });
  } catch (e) {
    toast({ text: `Couldn't export. ${errorText(e)}`, sticky: true, action: { label: "Try again", run: () => useApp.getState().openDialog("export") } });
  }
}

function Shape({ aspect }: { aspect: Preset["aspect"] }) {
  if (aspect === "audio") return <Icon name="audio" size={20} />;
  return <span className={`export-frame f${aspect}`} />;
}

/**
 * A Custom size and an Audio format aren't here: they're the choice itself,
 * so they sit under the tiles.
 */
function PresetSettings({
  preset,
  settings,
  encoders,
  footageFps,
  hardware,
  encoder,
  onChange,
  onHardware,
}: {
  preset: Preset;
  settings: Settings;
  encoders: Encoders;
  footageFps: number | null;
  hardware: boolean;
  encoder: string | undefined;
  onChange: (patch: Partial<Settings>) => void;
  onHardware: (on: boolean) => void;
}) {
  const kind = settings.format === "mp3" ? "MP3" : "AAC";
  const audio: Option<string>[] = pcm(settings)
    ? [{ value: "", label: settings.format === "wav" ? "WAV, uncompressed" : "Uncompressed (PCM)" }]
    : [
        ...(settings.audio_bitrate == null ? [{ value: "", label: `${kind}, the preset's own` }] : []),
        ...BITRATES.map((k) => ({ value: String(k), label: `${kind} ${k} kbps` })),
      ];
  const sound = (
    <div className="export-group">
      <SelectField
        label="Audio"
        options={audio}
        value={settings.audio_bitrate == null ? "" : String(settings.audio_bitrate)}
        onChange={(v) => onChange({ audio_bitrate: v ? Number(v) : null })}
      />
      {(preset.aspect === "custom" || preset.aspect === "audio") && (
        <div className="export-two">
          <div className="field">
            <span className="field-label">Sample rate</span>
            <Segmented label="Sample rate" options={SAMPLE_RATES} value={settings.sample_rate === 44100 ? "44100" : "48000"} onChange={(v) => onChange({ sample_rate: Number(v) })} tall />
          </div>
          <div className="field">
            <span className="field-label">Channels</span>
            <Segmented label="Channels" options={CHANNELS} value={settings.channels === 1 ? "1" : "2"} onChange={(v) => onChange({ channels: Number(v) })} tall />
          </div>
        </div>
      )}
    </div>
  );

  if (preset.aspect === "audio") return sound;

  const codec = settings.codec ?? "h264";
  const codecs: Option<Codec>[] = (["h264", "h265", "prores"] as const).map((c) => {
    const missing = codecMissing(c, encoders);
    const movOnly = c === "prores" && settings.format !== "mov";
    return { value: c, label: missing ? `${CODEC_LABELS[c]} (not in this FFmpeg)` : movOnly ? `${CODEC_LABELS[c]} (MOV only)` : CODEC_LABELS[c], disabled: Boolean(missing) || movOnly };
  });
  const sizes: [number, number][] = preset.aspect === "custom" ? [] : SIZES[preset.aspect];
  const sizeOptions: Option<string>[] = (sizes.some(([w, h]) => w === settings.width && h === settings.height) ? sizes : [[settings.width, settings.height] as [number, number], ...sizes]).map(([w, h]) => ({
    value: `${w}x${h}`,
    label: `${w} × ${h}`,
  }));
  const rateOptions: Option<string>[] = [
    { value: "source", label: footageFps ? `Same as the footage (${Math.round(footageFps * 100) / 100} fps)` : "Same as the footage" },
    ...RATES.map((r) => ({ value: String(r), label: `${r} fps` })),
  ];
  const rateField = (
    <SelectField
      label="Frame rate"
      options={rateOptions}
      value={settings.fps == null ? "source" : String(settings.fps)}
      onChange={(v) => onChange({ fps: v === "source" ? null : Number(v) })}
    />
  );
  const hwBlocked = noHardware(codec, encoders);
  // FFmpeg can list a graphics-card encoder that doesn't work here; the dry run tries it and falls back to the processor.
  const hwFailed = hardware && !hwBlocked && encoder !== undefined && encoder.startsWith("lib");
  const missing = codecMissing(codec, encoders);

  return (
    <>
      <div className="export-group">
        <div className="export-two">
          <div className="field">
            <span className="field-label">Format</span>
            <Segmented
              label="Format"
              options={VIDEO_FORMATS}
              value={settings.format as "mp4" | "mov"}
              onChange={(format) => onChange(format === "mp4" && codec === "prores" ? { format, codec: "h264" } : { format })}
              tall
            />
          </div>
          <SelectField label="Video codec" options={codecs} value={codec} onChange={(c) => onChange(c === "prores" ? { codec: c, audio_bitrate: null } : { codec: c })} />
        </div>
        {missing && <p className="field-error">{missing}. Choose another codec, or install a full FFmpeg build.</p>}
        <div className="export-two">
          {preset.aspect !== "custom" && (
            <SelectField
              label="Resolution"
              options={sizeOptions}
              value={`${settings.width}x${settings.height}`}
              onChange={(v) => {
                const [width, height] = v.split("x").map(Number);
                onChange({ width, height });
              }}
            />
          )}
          {rateField}
        </div>
        <div className="field">
          <span className="field-label">Quality</span>
          <Segmented label="Quality" options={QUALITY} value={settings.quality} onChange={(quality) => onChange({ quality })} tall />
        </div>
      </div>
      <div className="field">
        <span className="field-label">Captions</span>
        <Segmented label="Captions" options={CAPTIONS} value={settings.captions} onChange={(captions) => onChange({ captions })} tall />
      </div>
      {sound}
      <SwitchRow
        label="Use the graphics card"
        sub={
          hwBlocked
            ? `${hwBlocked}, so this file doesn't use it.`
            : hwFailed
              ? "The graphics card didn't work in a quick test, so this file is encoded by the processor."
              : "Faster, for every video file. Turn it off if a file comes out wrong."
        }
        checked={hardware && !hwBlocked}
        disabled={hwBlocked}
        onChange={onHardware}
      />
    </>
  );
}

export function ExportDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const projectPath = useApp((s) => s.project?.path ?? null);
  const projectName = useApp((s) => s.project?.name ?? "");
  const hasEdit = useApp((s) => Boolean(s.timeline?.segments.length));
  const footageFps = useApp((s) => s.timeline?.fps ?? null);
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [attempt, setAttempt] = useState(0);
  const [chosen, setChosen] = useState<string | null>(null);
  const [overrides, setOverrides] = useState<Overrides>({});
  const [name, setName] = useState("");
  const [hardware, setHardware] = useState(false);
  const [estimate, setEstimate] = useState<Estimate>({ state: "idle" });
  const [settingsOpen, setSettingsOpen] = useState(false);

  // The presets load the first time the dialog opens for a project (and on Try again); the choice and changes then stay while it's open.
  const loaded = useRef("");
  useEffect(() => {
    if (!open || !projectPath) return;
    const want = `${projectPath}#${attempt}`;
    if (loaded.current === want) return;
    loaded.current = want;
    setLoad({ state: "loading" });
    getPresets(projectPath).then(
      (list) => {
        if (loaded.current !== want) return;
        setLoad({ state: "ready", list });
        setChosen(list.presets.find((p) => p.default)?.id ?? list.presets[0]?.id ?? null);
        setOverrides({});
        setHardware(anyHardware(list.encoders));
      },
      (e: unknown) => {
        if (loaded.current !== want) return;
        // Opening the dialog again tries again.
        loaded.current = "";
        setLoad({ state: "failed", error: errorText(e) });
      },
    );
  }, [open, projectPath, attempt]);

  useEffect(() => setName(projectName), [projectName]);

  const presets = load.state === "ready" ? load.list.presets : [];
  const tiles = tilesOf(presets);
  const preset = presets.find((p) => p.id === chosen) ?? null;
  const tile = tiles.find((t) => preset && t.ids.includes(preset.id)) ?? null;
  const settings = preset ? settingsOf(preset, overrides) : null;
  const ticked = new Set(preset ? [preset.id] : []);
  const count = ticked.size;
  const args = projectPath ? exportArgs({ project: projectPath, presets, ticked, overrides, name, hardware }) : null;
  const groupName = useId();
  const settingsId = useId();
  const key = args ? JSON.stringify(args) : "";
  const badSize = preset?.aspect === "custom" && settings !== null && !sizeOk(settings);
  const change = (patch: Partial<Settings>) => {
    if (preset) setOverrides({ ...overrides, [preset.id]: { ...overrides[preset.id], ...patch } });
  };

  // The size estimate: a dry run a moment after the choices settle. It writes nothing.
  useEffect(() => {
    if (!open || !args || count === 0 || !hasEdit || badSize) {
      setEstimate({ state: "idle" });
      return;
    }
    let cancelled = false;
    setEstimate({ state: "estimating" });
    const timer = window.setTimeout(() => {
      estimateExport(args).then(
        (dry) => {
          if (!cancelled) setEstimate({ state: "ready", bytes: dry.files.reduce((n, f) => n + f.estimated_bytes, 0), encoders: Object.fromEntries(dry.files.map((f) => [f.preset, f.encoder])) });
        },
        (e: unknown) => {
          if (!cancelled) setEstimate({ state: "failed", error: errorText(e) });
        },
      );
    }, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // `key` stands for `args`, which is rebuilt on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- depending on `args` itself would re-estimate on every render
  }, [open, key, count, hasEdit, badSize]);

  const ready = load.state === "ready" && hasEdit;
  const blocked = !hasEdit ? "Put a video on V1 first" : load.state !== "ready" ? "The presets haven't loaded" : !preset ? "Choose a preset first" : badSize ? "Enter a width and height from 16 to 7680 pixels" : false;
  const go = () => {
    if (blocked || !args || !preset) return;
    onClose();
    void startExport(args);
  };

  const files = fileNames(name, presets, ticked, overrides);
  const note = !ready
    ? ""
    : estimate.state === "failed"
      ? `${summary(count, null)} Couldn't work out the size: ${estimate.error}`
      : summary(count, estimate.state === "ready" ? estimate.bytes : null);

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Export"
      description="Made from your original footage, always the whole video."
      width={640}
      className="export-dialog"
      footer={
        <>
          <span className="dialog-foot-note" aria-live="polite">
            {note}
          </span>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={blocked} onClick={go}>
            Export
          </Button>
        </>
      }
    >
      {!hasEdit ? (
        <EmptyState title="Nothing to export yet" text="Put a video on V1 first." />
      ) : load.state === "loading" ? (
        <div className="export-wait" role="status">
          <Spinner small />
          Loading the presets…
        </div>
      ) : load.state === "failed" ? (
        <div className="export-wait" role="alert">
          <p>Couldn't load the presets. {load.error}</p>
          <Button onClick={() => setAttempt((n) => n + 1)}>Try again</Button>
        </div>
      ) : (
        <form
          className="export-form"
          onSubmit={(e) => {
            e.preventDefault();
            go();
          }}
          noValidate
        >
          {/* A radio group: one Tab stop, the arrows choose. The chosen tile is the file made. */}
          <fieldset className="export-tiles">
            <legend className="field-label">Where is it going?</legend>
            <div className="export-tile-grid">
              {tiles.map((t) => {
                const on = t === tile;
                return (
                  <label key={t.key} className={on ? "export-tile on" : "export-tile"}>
                    <input
                      type="radio"
                      className="sr-only"
                      name={groupName}
                      value={t.key}
                      checked={on}
                      onChange={() => setChosen(t.ids[0]!)}
                      aria-describedby={`${groupName}-${t.key}`}
                    />
                    <span className="export-sample" aria-hidden="true">
                      <Shape aspect={t.aspect} />
                    </span>
                    <span className="export-tile-name">{t.label}</span>
                    <span id={`${groupName}-${t.key}`} className="export-tile-sub">
                      {t.sub}
                    </span>
                  </label>
                );
              })}
            </div>
            {load.list.warnings.map((w) => (
              <p key={w} className="field-hint">
                {w}
              </p>
            ))}
          </fieldset>

          {preset && settings && tile && (
            <>
              {preset.aspect === "custom" && (
                <div className="export-two">
                  <SizeField label="Width" value={settings.width} onChange={(width) => change({ width })} />
                  <SizeField label="Height" value={settings.height} onChange={(height) => change({ height })} />
                </div>
              )}
              {tile.ids.length > 1 && (
                <div className="export-two">
                  <div className="field">
                    <span className="field-label">Format</span>
                    <Segmented
                      label="Format"
                      options={tile.ids.map((id) => ({ value: id, label: (presets.find((p) => p.id === id)?.format ?? id).toUpperCase() }))}
                      value={preset.id}
                      onChange={setChosen}
                      tall
                    />
                  </div>
                </div>
              )}
              <section className="export-card" aria-labelledby={`${settingsId}-title`}>
                <div className="export-card-head">
                  <h3 id={`${settingsId}-title`} className="export-card-title">
                    Settings
                  </h3>
                  <Button aria-expanded={settingsOpen} aria-controls={settingsId} onClick={() => setSettingsOpen(!settingsOpen)}>
                    {settingsOpen ? "Done" : "Change"}
                  </Button>
                </div>
                {!settingsOpen && (
                  <p className="export-card-summary">
                    {summaryLines(preset, settings).map((l) => (
                      <span key={l}>{l}</span>
                    ))}
                  </p>
                )}
                {settingsOpen && (
                  <div id={settingsId} className="export-settings">
                    <PresetSettings
                      key={preset.id}
                      preset={preset}
                      settings={settings}
                      encoders={load.list.encoders}
                      footageFps={footageFps}
                      hardware={hardware}
                      encoder={estimate.state === "ready" ? estimate.encoders[preset.id] : undefined}
                      onChange={change}
                      onHardware={setHardware}
                    />
                  </div>
                )}
              </section>
            </>
          )}

          <Field
            label="File name"
            value={name}
            onChange={(e) => setName(e.target.value)}
            autoComplete="off"
            spellCheck={false}
            hint={
              projectPath && files.length > 0 ? (
                <>
                  Saved as{" "}
                  {files.map((f) => (
                    <code key={f} className="export-file">
                      {exportPath(projectPath, f)}
                    </code>
                  ))}
                </>
              ) : undefined
            }
          />
        </form>
      )}
    </Dialog>
  );
}
