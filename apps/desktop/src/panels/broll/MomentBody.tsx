import { useEffect, useMemo, useState, type FormEvent } from "react";
import { graphicPreview } from "../../graphics/preview";
import { baseName, clock } from "../../lib/format";
import { showChange } from "../changes/store";
import { useApp } from "../../state/store";
import { Button, type Unavailable } from "../../ui/Button";
import { Field, Segmented, SwitchRow } from "../../ui/controls";
import { editDraft, editGraphic, placeClip, placedItem, placeGraphic, useBroll, useDraft, type Draft } from "./actions";
import { FIELDS, KIND_LABEL, LAYOUTS, LENGTHS, SAMPLE_TEXT, type Layout, type Moment, type MomentKind } from "./model";

const KINDS: { value: MomentKind; label: string }[] = (["graphic", "clip"] as const).map((k) => ({ value: k, label: KIND_LABEL[k] }));
const LENGTH_OPTIONS = LENGTHS.map((s) => ({ value: String(s), label: `${s} s` }));

function Length({ value, onChange }: { value: number; onChange: (seconds: number) => void }) {
  return (
    <div className="bm-ctl">
      <span className="bm-label" aria-hidden="true">
        Length
      </span>
      <Segmented label="Length" options={LENGTH_OPTIONS} value={String(value)} onChange={(v) => onChange(Number(v))} />
    </div>
  );
}

/** Drawn at the moment it's all on screen. */
function LayoutStill({ layout }: { layout: Layout }) {
  const project = useApp((s) => s.project?.path ?? "");
  const style = useApp((s) => s.timeline?.graphics_style);
  const fps = useApp((s) => s.timeline?.fps ?? 30);
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    if (!project) return;
    let alive = true;
    const text = SAMPLE_TEXT[layout];
    graphicPreview({ project, layout, main: text.main, small: text.small, still: true, size: 320 }, [style, fps])
      .then((p) => alive && setSrc(p?.frames[0] ?? null))
      .catch((e: unknown) => console.warn(`Couldn't draw the ${layout} layout's picture.`, e));
    return () => {
      alive = false;
    };
  }, [project, layout, style, fps]);
  return <span className="bm-thumb">{src && <img src={src} alt="" draggable={false} />}</span>;
}

function LayoutPicker({ value, onChange }: { value: Layout; onChange: (layout: Layout) => void }) {
  return (
    <div className="bm-layouts" role="group" aria-label="Graphic layout">
      {LAYOUTS.map((l) => (
        <button key={l.id} type="button" className="bm-lay" aria-pressed={l.id === value} onClick={() => onChange(l.id)}>
          <LayoutStill layout={l.id} />
          {l.label}
        </button>
      ))}
    </div>
  );
}

function GraphicForm({ m, d }: { m: Moment; d: Draft }) {
  const g = d.graphic;
  const fields = FIELDS[g.layout];
  return (
    <>
      {d.retired && <p className="br-note">This graphic was made with HTML in an older version and isn't drawn any more. Pick a layout to replace it.</p>}
      {d.mark && <p className="br-note">This highlights a box of the picture under it. Pick a layout to put a graphic here instead.</p>}
      {d.drawing && <p className="br-note">This is a drawing, made part by part. Ask the agent to change it, or pick a layout to put a graphic here instead.</p>}
      <LayoutPicker value={g.layout} onChange={(layout) => editGraphic(m, { layout })} />
      <Field label={fields.main} hint={fields.mainHint} value={g.main} onChange={(e) => editGraphic(m, { main: e.target.value })} autoComplete="off" />
      <Field label={fields.small} hint={fields.smallHint} value={g.small} onChange={(e) => editGraphic(m, { small: e.target.value })} autoComplete="off" />
      <Length value={g.seconds} onChange={(seconds) => editGraphic(m, { seconds })} />
      <div className="bm-blend" role="group" aria-labelledby={`bm-blend-${m.id}`}>
        <span className="bm-label" id={`bm-blend-${m.id}`}>
          Blend with the shot
        </span>
        <SwitchRow label="Behind the speaker" sub="Needs the person cut-out, which comes later" checked={false} onChange={() => undefined} disabled />
        <SwitchRow label="Match the grade" checked={g.blend.grade} onChange={(on) => editGraphic(m, { blend: { ...g.blend, grade: on } })} />
        <SwitchRow label="Move with the camera" checked={g.blend.drift} onChange={(on) => editGraphic(m, { blend: { ...g.blend, drift: on } })} />
        <SwitchRow label="Grain and motion blur" checked={g.blend.grain} onChange={(on) => editGraphic(m, { blend: { ...g.blend, grain: on } })} />
      </div>
    </>
  );
}

function ClipForm({ m, d }: { m: Moment; d: Draft }) {
  const all = useApp((s) => s.status?.clips);
  const clips = useMemo(() => all?.filter((c) => c.kind === "video" || c.kind === "image"), [all]);
  const setView = useApp((s) => s.setView);
  const name = `bm-clip-${m.id}`;
  if (!clips?.length) {
    return (
      <div className="bm-status">
        <span className="br-note">No video or image files in Media yet.</span>
        <Button className="br-small" onClick={() => setView({ tab: "media" })}>
          Open Media
        </Button>
      </div>
    );
  }
  return (
    <>
      <fieldset className="bm-files">
        <legend className="bm-label">From Media</legend>
        {clips.map((c) => (
          <label key={c.id} className="bm-file">
            <input type="radio" name={name} checked={d.media === c.id} onChange={() => editDraft(m, { media: c.id })} />
            <span className={c.kind === "image" ? "thumb image" : "thumb"} aria-hidden="true" />
            <span className="mtext">
              <span className="name">{baseName(c.file)}</span>
              <span className="m">{c.kind === "image" ? "Still image" : clock(c.duration)}</span>
            </span>
          </label>
        ))}
      </fieldset>
      <Length value={d.clipSeconds} onChange={(clipSeconds) => editDraft(m, { clipSeconds })} />
    </>
  );
}

function placeBlock(m: Moment, d: Draft, v2Locked: boolean, placing: boolean): Unavailable {
  if (placing) return "Placing…";
  if (m.at === null) return "These words are cut from the edit, so there's nowhere to place it.";
  if (v2Locked) return "V2 is locked. Unlock it on the timeline first.";
  if (d.kind === "graphic" && !d.graphic.main.trim()) return `Add the ${FIELDS[d.graphic.layout].main.toLowerCase()} first.`;
  if (d.kind === "clip" && !d.media) return "Pick a file first.";
  return false;
}

export function MomentBody({ m, id }: { m: Moment; id: string }) {
  const d = useDraft(m);
  const placing = useBroll((s) => s.placing === m.id);
  const item = m.item;
  const v2Locked = useApp((s) => s.timeline?.tracks.find((t) => t.id === "v2")?.locked ?? false);
  const onV2 = !!placedItem(m);
  const waiting = m.state === "waiting";
  const block = placeBlock(m, d, v2Locked, placing);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (block || waiting) return;
    if (d.kind === "graphic") void placeGraphic(m);
    else void placeClip(m);
  };

  return (
    <form className="bm-body" id={id} onSubmit={submit} aria-label={`B-roll for “${m.quote}”`} noValidate>
      {m.quote.length > 90 && <p className="bm-full">“{m.quote}”</p>}
      <Segmented label="Kind of B-roll" options={KINDS} value={d.kind} onChange={(kind) => editDraft(m, { kind })} />
      {d.kind === "graphic" && <GraphicForm m={m} d={d} />}
      {d.kind === "clip" && <ClipForm m={m} d={d} />}
      {waiting ? (
        <div className="bm-place">
          <span className="br-note">The agent placed this.</span>
          {item && (
            <button type="button" className="linkbtn" onClick={() => showChange(item)}>
              Show in Changes
            </button>
          )}
        </div>
      ) : (
        <div className="bm-place">
          <Button variant="primary" type="submit" disabled={block}>
            {placing ? "Placing…" : onV2 || item ? "Replace on V2" : "Place on V2"}
          </Button>
          {item && onV2 && (
            <button type="button" className="linkbtn" onClick={() => showChange(item)}>
              Show in Changes
            </button>
          )}
        </div>
      )}
    </form>
  );
}
