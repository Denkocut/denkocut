// SPDX-License-Identifier: AGPL-3.0-only

import { memo, useEffect, useId } from "react";
import { clockShort, plural } from "../../lib/format";
import { hoverChange, useIsHovered } from "../../state/marks";
import { playback } from "../../state/playback";
import { useApp } from "../../state/store";
import { Button } from "../../ui/Button";
import { EmptyState, PanelHeader, Spinner } from "../../ui/bits";
import { Icon } from "../../ui/Icon";
import {
  addMoment,
  askAgent,
  loadBrandKit,
  pickStyle,
  reloadMoments,
  suggestMoments,
  toggleMoment,
  useBroll,
  useLoadMoments,
} from "./actions";
import { MomentBody } from "./MomentBody";
import { brandKitSet, KIND_LABEL, momentStateText, readStyle, sampleVars, STYLES, styleReason, styleRowText, upcomingStyle, type Look, type Moment } from "./model";
import { useChanges } from "../changes/store";
import { clearTranscriptPick, useTranscriptPick } from "./pick";
import "../../styles/broll.css";

function Sample({ id, look }: { id: string; look?: Look | null }) {
  return (
    <span className="br-sample" style={sampleVars(id, look)} aria-hidden="true">
      <span className="br-aa">Aa</span>
      <i />
    </span>
  );
}

function StyleRow() {
  const timeline = useApp((s) => s.timeline);
  const proposals = useChanges((s) => s.proposals);
  const open = useBroll((s) => s.styleOpen);
  const kit = useBroll((s) => s.brandKit);
  const openDialog = useApp((s) => s.openDialog);
  const listId = useId();
  // An engine without graphics styles leaves the field out of the timeline altogether.
  if (timeline && timeline.graphics_style === undefined) {
    return (
      <div className="br-style">
        <div className="br-style-row is-static">
          <Sample id="clean" />
          <span className="sw-label">
            <span className="br-style-name">
              <span className="br-k">Style</span> Needs a newer engine
            </span>
            <span className="sw-sub">Update DenkoCut to give graphics one style across the video</span>
          </span>
        </div>
      </div>
    );
  }
  const hasKit = brandKitSet(kit);
  // Nothing picked and no graphics yet: show the style the first graphic will get, not the engine's fallback.
  const upcoming = upcomingStyle(proposals, timeline?.tracks ?? [], hasKit);
  const style = upcoming ? null : readStyle(timeline?.graphics_style);
  const text = upcoming ? { name: STYLES.find((o) => o.id === upcoming)?.name ?? upcoming, sub: "Applied with the first graphic" } : styleRowText(style, styleReason(proposals));
  return (
    <div className="br-style">
      <button
        type="button"
        className="br-style-row"
        aria-expanded={open}
        aria-controls={listId}
        onClick={() => useBroll.setState({ styleOpen: !open })}
      >
        <Sample id={upcoming ?? style?.id ?? "clean"} look={style?.look} />
        <span className="sw-label">
          <span className="br-style-name">
            <span className="br-k">Style</span> {text.name}
          </span>
          <span className="sw-sub">{text.sub}</span>
        </span>
        <Icon name="caretDown" className="br-chev" />
      </button>
      {open && (
        <div className="br-style-list" id={listId} role="group" aria-label="Graphics style">
          {STYLES.map((o) => {
            const setup = o.id === "brand" && !hasKit;
            const on = style?.id === o.id;
            return (
              <button
                key={o.id}
                type="button"
                className={["br-style-opt", setup ? "setup" : ""].filter(Boolean).join(" ")}
                aria-pressed={on}
                onClick={() => {
                  if (setup) openDialog("brandKit");
                  else if (!on) void pickStyle(o.id);
                }}
              >
                {setup ? (
                  <span className="br-sample" aria-hidden="true">
                    <span className="br-aa">Aa</span>
                  </span>
                ) : (
                  <Sample id={o.id} />
                )}
                <span className="sw-label">
                  {o.name}
                  {!setup && <span className="sw-sub">{o.sub}</span>}
                </span>
                {setup && <span className="br-setup">Set up</span>}
              </button>
            );
          })}
          <div className="br-style-more">
            {hasKit && (
              <button type="button" className="linkbtn" onClick={() => openDialog("brandKit")}>
                Edit your brand kit
              </button>
            )}
            <button
              type="button"
              className="linkbtn"
              onClick={() => {
                useBroll.setState({ styleOpen: false });
                askAgent("Suggest another graphics style for this video, and say why it suits it: ");
              }}
            >
              Ask the agent for another style
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

const MomentRow = memo(function MomentRow({ m }: { m: Moment }) {
  const open = useBroll((s) => s.open === m.id);
  const item = m.item;
  const lit = useIsHovered(item ?? "\u0000");
  const bodyId = `bm-body-${m.id}`;
  const cls = ["bm", open ? "sel" : "", m.state === "waiting" ? "wait" : "", m.state === "placed" ? "placed" : "", lit ? "lit" : ""].filter(Boolean).join(" ");
  return (
    <li className={cls} onPointerEnter={() => item && hoverChange(item)} onPointerLeave={() => item && hoverChange(null)}>
      <div className="bm-row">
        {m.at === null ? (
          <span className="bm-tc none" title="These words are cut from the edit">
            Cut
          </span>
        ) : (
          <button
            type="button"
            className="bm-tc"
            tabIndex={-1}
            aria-label={`Play from ${clockShort(m.at)}`}
            onClick={() => {
              playback.seek(m.at ?? 0);
              playback.play();
            }}
          >
            {clockShort(m.at)}
          </button>
        )}
        <button
          type="button"
          className="bm-open"
          aria-expanded={open}
          aria-controls={open ? bodyId : undefined}
          onClick={() => {
            if (!open && m.at !== null) playback.seek(m.at);
            toggleMoment(m.id);
          }}
        >
          <span className="bm-q">“{m.quote}”</span>
          <span className="bm-meta">
            <span className="bm-kind">{KIND_LABEL[m.kind]}</span>
            <span className="bm-state">{momentStateText(m)}</span>
          </span>
        </button>
      </div>
      {open && <MomentBody m={m} id={bodyId} />}
    </li>
  );
});

function Moments() {
  const transcribed = useApp((s) => s.status?.clips.some((c) => c.transcribed) ?? false);
  const setView = useApp((s) => s.setView);
  const moments = useBroll((s) => s.moments);
  const read = useBroll((s) => s.read);
  const loading = useBroll((s) => s.loading);
  const error = useBroll((s) => s.error);
  const missing = useBroll((s) => s.missing);
  const suggesting = useBroll((s) => s.suggesting);
  const adding = useBroll((s) => s.adding);
  const actionError = useBroll((s) => s.actionError);
  const note = useBroll((s) => s.note);
  const pick = useTranscriptPick();
  const known = pick ? moments.some((m) => m.words === pick.words) : false;

  let body;
  if (missing) {
    body = <EmptyState title="Needs a newer engine" text="Update DenkoCut, then open this tab again." />;
  } else if (!read && loading) {
    body = (
      <p className="br-loading" role="status">
        <Spinner /> Reading the moments…
      </p>
    );
  } else if (error) {
    body = (
      <div className="br-failed" role="alert">
        <p>Couldn't read the moments. {error}</p>
        <Button onClick={reloadMoments}>Try again</Button>
      </div>
    );
  } else if (moments.length === 0 && !transcribed) {
    body = (
      <EmptyState
        title="Moments need words"
        text="Transcribe your clips first."
        action={<Button onClick={() => setView({ tab: "transcript" })}>Open Transcript</Button>}
      />
    );
  } else if (moments.length === 0) {
    body = (
      <EmptyState
        title="No moments yet"
        text="Suggest moments finds the lines that could use B-roll. Or select words in the Transcript and add them here."
        action={
          <Button onClick={() => void suggestMoments()} disabled={suggesting ? "Suggesting…" : false}>
            Suggest moments
          </Button>
        }
      />
    );
  } else {
    body = (
      <ol className="bm-list">
        {moments.map((m) => (
          <MomentRow key={m.id} m={m} />
        ))}
      </ol>
    );
  }

  return (
    <section className="br-moments" aria-labelledby="br-moments-title">
      <h3 id="br-moments-title" className="group-label">
        Moments from the transcript
      </h3>
      {pick && !known && !missing && (
        <div className="br-pick">
          <span className="br-pick-q">“{pick.quote}”</span>
          <span className="br-pick-actions">
            <Button className="br-small" onClick={() => void addMoment(pick.words).then(clearTranscriptPick)} disabled={adding ? "Adding…" : false}>
              Add as a moment
            </Button>
            <button type="button" className="linkbtn" onClick={clearTranscriptPick}>
              Dismiss
            </button>
          </span>
        </div>
      )}
      {actionError && (
        <p className="br-error" role="alert">
          {actionError}
        </p>
      )}
      {note && (
        <p className="br-note br-found" role="status">
          {note}{" "}
          <button type="button" className="linkbtn" onClick={() => askAgent("Find more moments in the transcript that could use B-roll, and add them: ")}>
            Ask the agent
          </button>
        </p>
      )}
      {body}
    </section>
  );
}

export function BrollPanel() {
  const project = useApp((s) => s.project?.path ?? null);
  const moments = useBroll((s) => s.moments);
  const suggesting = useBroll((s) => s.suggesting);
  const missing = useBroll((s) => s.missing);
  useLoadMoments();

  useEffect(() => {
    if (!project) return;
    void loadBrandKit();
  }, [project]);

  if (!project) {
    return (
      <>
        <PanelHeader id="side-panel-title" title="B-roll" />
        <div className="panel-body scroll">
          <EmptyState title="No project open" text="Open a folder of clips, and the moments that could use B-roll show here." />
        </div>
      </>
    );
  }
  const placed = moments.filter((m) => m.state === "placed").length;
  const sub = moments.length ? `${plural(moments.length, "moment")}, ${placed} placed` : undefined;
  return (
    <>
      <PanelHeader
        id="side-panel-title"
        title="B-roll"
        sub={sub}
        action={
          moments.length > 0 && !missing ? (
            <Button variant="ghost" onClick={() => void suggestMoments()} disabled={suggesting ? "Suggesting…" : false}>
              {suggesting ? "Suggesting…" : "Suggest moments"}
            </Button>
          ) : undefined
        }
      />
      <div className="panel-body scroll br-body">
        <StyleRow />
        <Moments />
      </div>
    </>
  );
}
