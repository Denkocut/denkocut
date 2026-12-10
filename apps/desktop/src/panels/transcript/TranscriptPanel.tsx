import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { getTranscription, useTranscription } from "../../engine/transcription";
import { ModelDownload, TranscriptionSettings } from "../../shell/TranscriptionSettings";
import { plural } from "../../lib/format";
import { importMedia } from "../../state/project";
import { useApp } from "../../state/store";
import { errorText } from "../../state/tasks";
import { mayHaveSpeech, noSpeech } from "../../state/transcribeOrder";
import { EmptyState, PanelHeader, Spinner } from "../../ui/bits";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Popover } from "../../ui/Popover";
import { transcribe, TRANSCRIBING, useTranscriptData } from "./data";
import { buildDoc } from "./model";
import { TranscriptDoc } from "./TranscriptDoc";

const SKELETON = [92, 78, 86, 44, 88, 70, 58];

function Skeleton() {
  return (
    <div className="tr-skeleton" aria-hidden="true">
      {SKELETON.map((w, i) => (
        <span key={i} style={{ width: `${w}%` }} />
      ))}
    </div>
  );
}

/** Read when it's about to matter. */
function useEngineNote(wanted: boolean): string {
  const settings = useTranscription((s) => s.settings);
  useEffect(() => {
    if (wanted) void getTranscription().catch(() => undefined);
  }, [wanted]);
  const engine = settings?.engines.find((e) => e.id === settings.engine);
  if (engine?.cloud) return `Sends each clip's sound to ${engine.name}, which bills your account.`;
  return "Runs on this computer. Nothing is uploaded.";
}

/** Hidden until the settings are read. */
function EngineButton() {
  const settings = useTranscription((s) => s.settings);
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    void getTranscription().catch(() => undefined);
  }, []);
  const name = settings?.engines.find((e) => e.id === settings.engine)?.name;
  if (!name) return null;
  return (
    <>
      <Button ref={ref} variant="ghost" className="tr-engine" aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <span className="sr-only">Speech engine: </span>
        <span className="tr-engine-name">{name}</span>
        <Icon name="caretDown" />
      </Button>
      <Popover open={open} anchor={ref} side="bottom-end" labelledBy="transcription-h" width={340} className="tr-engine-pop" onClose={() => setOpen(false)}>
        <TranscriptionSettings open={open} />
      </Popover>
    </>
  );
}

export function TranscriptPanel() {
  const project = useApp((s) => s.project);
  const status = useApp((s) => s.status);
  const timeline = useApp((s) => s.timeline);
  const busy = useApp((s) => s.busy);
  const background = useApp((s) => s.transcribingInBackground);
  const progress = useApp((s) => s.progress);
  const { data, error, reload } = useTranscriptData(project?.path ?? null, status);
  const [failed, setFailed] = useState<string | null>(null);
  const downloading = useTranscription((st) => st.downloading);

  const doc = useMemo(() => (status && data ? buildDoc(status, data.media, data.proposals, timeline) : null), [status, data, timeline]);

  const clips = status?.clips ?? [];
  // Not a video without an audio track, nor one the speech check heard no one in (music, background sound).
  const speaking = clips.filter(mayHaveSpeech);
  const speechless = clips.some(noSpeech);
  const untranscribed = speaking.filter((c) => !c.transcribed);
  const transcribing = busy === TRANSCRIBING || background;
  // The engine's progress lines belong to the running task, which may be another one.
  const line = busy === TRANSCRIBING ? progress : "";
  const where = useEngineNote(untranscribed.length > 0 && !transcribing);

  const start = () => {
    if (!project) return;
    setFailed(null);
    transcribe(project.path).catch((e: unknown) => setFailed(errorText(e)));
  };
  const transcribeLabel = untranscribed.length === 1 ? "Transcribe the clip" : `Transcribe ${plural(untranscribed.length, "clip")}`;

  let sub: string | undefined;
  let body: ReactNode;
  if (speaking.length === 0 && speechless) {
    body = <EmptyState title="No speech found" text="Cut these clips on the timeline, or use them as B-roll." />;
  } else if (speaking.length === 0) {
    body = <EmptyState title="Nothing to transcribe" text="Add video or audio with speech, and what was said shows here to read and edit." action={<Button onClick={() => void importMedia()}>Add media</Button>} />;
  } else if (downloading && untranscribed.length > 0 && !doc?.wordCount) {
    body = (
      <div className="tr-wait tr-download">
        <ModelDownload />
        <p className="field-hint">Transcribing starts when it&rsquo;s downloaded.</p>
      </div>
    );
  } else if (transcribing && !doc?.wordCount) {
    body = (
      <div className="tr-wait" aria-busy="true">
        <p className="tr-progress" role="status">
          <Spinner small />
          <span className="truncate">{line || "Transcribing…"}</span>
        </p>
        <Skeleton />
      </div>
    );
  } else if (failed && !doc?.wordCount) {
    body = <EmptyState title="Couldn't transcribe" text={failed} action={<Button onClick={start}>Try again</Button>} />;
  } else if (untranscribed.length === speaking.length) {
    body = (
      <EmptyState
        title="No transcript yet"
        text={where}
        action={
          <Button variant="primary" onClick={start} disabled={busy ? `Waiting for ${busy.toLowerCase()} to finish` : false}>
            {transcribeLabel}
          </Button>
        }
      />
    );
  } else if (!doc) {
    body = error ? <EmptyState title="Couldn't read the transcript" text={error} action={<Button onClick={reload}>Try again</Button>} /> : <Skeleton />;
  } else if (doc.wordCount === 0) {
    body = <EmptyState title="No speech found" text="Cut these clips on the timeline, or use them as B-roll." />;
  } else {
    const cut = doc.clips.reduce((n, c) => n + (c.inEdit ? c.words.filter((w) => !w.kept).length : 0), 0);
    sub = cut > 0 ? `${plural(doc.wordCount, "word")}, ${cut} cut` : `${plural(doc.wordCount, "word")}. Select words to cut them.`;
    body = (
      <>
        {error && (
          <p className="tr-note" role="status">
            <span>This may be out of date. {error}</span>
            <button type="button" className="linkbtn" onClick={reload}>
              Try again
            </button>
          </p>
        )}
        {transcribing ? (
          <p className="tr-note" role="status">
            <Spinner small />
            <span className="truncate">{line || "Transcribing the new clips…"}</span>
          </p>
        ) : failed ? (
          <p className="tr-note" role="status">
            <span>Couldn't transcribe. {failed}</span>
            <button type="button" className="linkbtn" onClick={start}>
              Try again
            </button>
          </p>
        ) : (
          untranscribed.length > 0 && (
            <p className="tr-note">
              <span>{untranscribed.length === 1 ? "1 clip isn't transcribed yet." : `${untranscribed.length} clips aren't transcribed yet.`}</span>
              <button type="button" className="linkbtn" onClick={start}>
                Transcribe
              </button>
            </p>
          )
        )}
        <TranscriptDoc doc={doc} />
      </>
    );
  }

  return (
    <>
      <PanelHeader id="side-panel-title" title="Transcript" sub={sub} action={<EngineButton />} />
      <div className="panel-body tr-body">{body}</div>
    </>
  );
}
