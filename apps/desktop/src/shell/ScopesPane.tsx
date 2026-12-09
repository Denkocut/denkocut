// SPDX-License-Identifier: AGPL-3.0-only
// While playing, the last scopes stay, since the store's playhead only moves
// when playback stops.

import { useEffect, useMemo, useState } from "react";
import type { TimelineV2 } from "../engine/timeline";
import { fileSrc } from "../lib/bridge";
import { timecode } from "../lib/format";
import { segmentAt } from "../player/engine";
import { createRefresher, failureKind, getScopes, SCOPE_KINDS, type ScopeKind, type Scopes, type ScopesRequest } from "../player/scopes";
import { useApp } from "../state/store";
import { Spinner } from "../ui/bits";
import { Button } from "../ui/Button";
import { Segmented } from "../ui/controls";
import "../styles/scopes.css";

const NAMES: Record<ScopeKind, string> = { waveform: "Waveform", parade: "Parade", vectorscope: "Vectorscope" };

/** Which scopes show and whether they read before or after the grade: kept for the session. */
let remembered: { kinds: ScopeKind[]; graded: boolean } = { kinds: [...SCOPE_KINDS], graded: true };

/** Each edit gets a number, so a new edit asks again for the same frame. */
const revisions = new WeakMap<TimelineV2, number>();
let nextRevision = 1;
function revisionOf(tl: TimelineV2 | null): number {
  if (!tl) return 0;
  let n = revisions.get(tl);
  if (n === undefined) {
    n = nextRevision++;
    revisions.set(tl, n);
  }
  return n;
}

type Shown = { scopes: Scopes; at: number; graded: boolean };
type Status = { kind: "idle" | "loading" } | { kind: "missing" } | { kind: "failed"; message: string };

const pct = (v: number) => `${v.toFixed(1)}%`;
/** Skin against the skin line: "On the line", "3° yellower", "4° redder", or "None" when no skin was found. */
const skinText = (deg: number | null | undefined) => {
  if (deg == null) return "None";
  const n = Math.round(deg);
  return n === 0 ? "On the line" : `${Math.abs(n)}° ${n > 0 ? "yellower" : "redder"}`;
};

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
}

export function ScopesPane() {
  const project = useApp((s) => s.project?.path ?? null);
  const timeline = useApp((s) => s.timeline);
  const playhead = useApp((s) => s.playhead);
  const [kinds, setKinds] = useState<ScopeKind[]>(remembered.kinds);
  const [graded, setGraded] = useState(remembered.graded);
  const [shown, setShown] = useState<Shown | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    remembered = { kinds, graded };
  }, [kinds, graded]);

  const refresher = useMemo(
    () =>
      createRefresher(
        200,
        async (r: ScopesRequest) => ({ scopes: await getScopes(r), at: r.at, graded: r.graded }),
        (outcome) => {
          if (outcome.ok) {
            setShown(outcome.value);
            setStatus({ kind: "idle" });
          } else if (failureKind(outcome.error) === "missing") {
            setStatus({ kind: "missing" });
          } else {
            setStatus({ kind: "failed", message: outcome.error instanceof Error ? outcome.error.message : "The engine couldn't draw the scopes." });
          }
        },
      ),
    [],
  );
  useEffect(() => () => refresher.cancel(), [refresher]);

  // A picture at the playhead: a piece of the main video, not a gap or past the end.
  const segs = timeline?.segments ?? [];
  const i = segmentAt(segs, playhead);
  const picture = i >= 0 && segs[i]!.kind !== "gap";
  const revision = revisionOf(timeline);
  const wantedKinds = useMemo(() => SCOPE_KINDS.filter((k) => kinds.includes(k)), [kinds]);

  useEffect(() => {
    if (!project || !picture || wantedKinds.length === 0) {
      refresher.cancel();
      return;
    }
    const key = [project, playhead.toFixed(3), graded, wantedKinds.join(","), revision, retry].join("|");
    setStatus((s) => (s.kind === "missing" ? s : { kind: "loading" }));
    refresher.request(key, { project, at: playhead, kinds: wantedKinds, graded });
  }, [project, picture, playhead, graded, wantedKinds, revision, retry, refresher]);

  const toggle = (k: ScopeKind) => setKinds((list) => (list.includes(k) ? list.filter((x) => x !== k) : [...list, k]));
  const stats = shown?.scopes.stats;

  let message: { title: string; text: string; retry?: boolean } | null = null;
  if (!picture) message = { title: "No picture at the playhead", text: "Move the playhead onto a clip to read its colour." };
  else if (status.kind === "missing") message = { title: "Scopes need a newer engine", text: "Update DenkoCut, then try again.", retry: true };
  else if (status.kind === "failed") message = { title: "The scopes didn't draw", text: status.message, retry: true };
  else if (wantedKinds.length === 0) message = { title: "No scopes on", text: "Turn on a scope above to see it." };

  return (
    <aside className="scopes" aria-label="Scopes">
      <div className="scopes-head">
        <div className="seg scopes-kinds" role="group" aria-label="Show scopes">
          {SCOPE_KINDS.map((k) => (
            <button key={k} type="button" aria-pressed={kinds.includes(k)} onClick={() => toggle(k)}>
              {NAMES[k]}
            </button>
          ))}
        </div>
        <Segmented
          label="Scopes read the frame"
          options={[
            { value: "before", label: "Before grade" },
            { value: "after", label: "After grade" },
          ]}
          value={graded ? "after" : "before"}
          onChange={(v) => setGraded(v === "after")}
        />
      </div>

      <div className="scopes-body">
        {message ? (
          <div className="scopes-note" role="status">
            <p className="scopes-note-title">{message.title}</p>
            <p>{message.text}</p>
            {message.retry && (
              <Button onClick={() => setRetry((n) => n + 1)}>Try again</Button>
            )}
          </div>
        ) : (
          wantedKinds.map((k) => {
            const path = shown?.scopes.images[k];
            const src = path ? fileSrc(path) : null;
            return (
              <figure key={k} className={`scope scope-${k}`}>
                <div className="scope-img">
                  {src ? <img src={src} alt={`${NAMES[k]} of the frame at ${timecode(shown?.at ?? 0)}`} draggable={false} /> : <span className="scope-wait">Reading the frame…</span>}
                </div>
                <figcaption>{NAMES[k]}</figcaption>
              </figure>
            );
          })
        )}
      </div>

      {stats && picture && (
        <dl className="scopes-stats" aria-label="Frame numbers">
          <Stat label="Luma low" value={stats.luma.min.toFixed(1)} />
          <Stat label="Luma mean" value={stats.luma.mean.toFixed(1)} />
          <Stat label="Luma high" value={stats.luma.max.toFixed(1)} />
          {stats.clipped && <Stat label="Crushed" value={pct(stats.clipped.shadows_pct)} />}
          {stats.clipped && <Stat label="Blown" value={pct(stats.clipped.highlights_pct)} />}
          {stats.face && <Stat label="Face" value={stats.face.luma_p50.toFixed(1)} />}
          <Stat label="Skin" value={skinText(stats.skin?.off_line_deg)} />
        </dl>
      )}
      <p className="scopes-foot" aria-live="polite">
        {status.kind === "loading" ? <Spinner small /> : null}
        {shown && picture ? <span>{`${shown.graded ? "After" : "Before"} grade, frame at ${timecode(shown.at)}`}</span> : null}
      </p>
    </aside>
  );
}
