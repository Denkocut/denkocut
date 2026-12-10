// The same settings as `denkocut transcription`. A cloud service's key is kept
// in the system keychain and read by the engine.

import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  downloadModel,
  getTranscription,
  isService,
  removeModel,
  setTranscription,
  stopDownload,
  useTranscription,
  type SpeechEngine,
  type SpeechService,
  type Transcription,
} from "../engine/transcription";
import { canUse, plansLine, seePlans, useCloudSession } from "../cloud";
import { clearApiKey, saveApiKey } from "../keys";
import { errorText } from "../state/tasks";
import { Button, Tool } from "../ui/Button";
import { Field, SelectField } from "../ui/controls";
import { Icon } from "../ui/Icon";
import { LockedCard } from "../ui/LockedCard";

const NOTE: Record<SpeechEngine, string> = {
  whisper: "Runs on this computer, in about 100 languages, and writes down filler words and stutters so they're easy to cut. Nothing is uploaded.",
  "parakeet-v2": "Runs on this computer, in English only, about 7 times faster than Whisper. It misses more filler words and stutters. Nothing is uploaded.",
  "parakeet-v3": "Runs on this computer, in 25 European languages, about 7 times faster than Whisper. It can skip a sentence now and then. Nothing is uploaded.",
  deepgram: "Sends each clip's sound to Deepgram, which bills your Deepgram account. DenkoCut asks Deepgram not to train on it.",
  assemblyai: "Sends each clip's sound to AssemblyAI, which bills your AssemblyAI account. AssemblyAI may train on it unless you turn that off in your account.",
  elevenlabs: "Sends each clip's sound to ElevenLabs, which bills your ElevenLabs account. ElevenLabs may train on it unless you turn that off in your account.",
  denkocut: "Sends each clip's sound, never the picture, to DenkoCut, which takes DenkoCut AI credits for each minute of sound. It isn't used to train AI.",
};

const megabytes = new Intl.NumberFormat(undefined, { style: "unit", unit: "megabyte", maximumFractionDigits: 0 });
const mb = (bytes: number) => megabytes.format(bytes / 1e6);

export function TranscriptionSettings({ open, compact = false }: { open: boolean; compact?: boolean }) {
  const settings = useTranscription((s) => s.settings);
  const session = useCloudSession();
  const [terms, setTerms] = useState("");
  const [error, setError] = useState<string | null>(null);
  const named = compact ? { "aria-label": "Transcription" } : { "aria-labelledby": "transcription-h" };

  useEffect(() => {
    if (!open) return;
    let live = true;
    getTranscription().then(
      (s) => {
        if (!live) return;
        setTerms(s.terms.join(", "));
        setError(null);
      },
      (e: unknown) => live && setError(`Couldn't read the transcription settings. ${errorText(e)}`),
    );
    return () => {
      live = false;
    };
  }, [open]);

  const save = (change: { engine?: SpeechEngine; terms?: string }) =>
    setTranscription(change).then(
      () => setError(null),
      (e: unknown) => setError(`Couldn't save it. ${errorText(e)}`),
    );

  if (!settings) {
    return (
      <section className="settings-section" {...named}>
        {!compact && <h3 id="transcription-h">Transcription</h3>}
        {error && (
          <p className="field-error" role="alert">
            {error}
          </p>
        )}
      </section>
    );
  }

  const current = settings.engines.find((e) => e.id === settings.engine);
  // DenkoCut's own cloud is offered only in a build that has one.
  const options = settings.engines
    .filter((e) => e.id !== "denkocut" || session.available || settings.engine === "denkocut")
    .map((e) => ({
      value: e.id,
      label:
        e.id === "denkocut"
          ? `${e.name} (cloud, your credits)`
          : e.cloud
            ? `${e.name} (cloud, your key)`
            : e.model?.found
              ? e.id === "whisper"
                ? `${e.name} (recommended)`
                : e.name
              : `${e.name} (not downloaded)`,
    }));

  return (
    <section className="settings-section" {...named}>
      {!compact && <h3 id="transcription-h">Transcription</h3>}
      <div className="settings-groups">
        <div className="settings-group">
          <SelectField label="Speech engine" options={options} value={settings.engine} onChange={(engine) => void save({ engine })} />
          <p className="field-hint">{NOTE[settings.engine]}</p>
          {current && <Model engine={current} removable={!compact} />}
          {settings.engine === "denkocut" && session.available && !session.signedIn && <p className="field-error">Sign in to DenkoCut from the account menu to use it.</p>}
          {settings.engine === "denkocut" && session.signedIn && !canUse(session, "cloudSpeech") && (
            <LockedCard title="Transcribe in the cloud" text="Fast and accurate on any computer, without a model to download." plan={plansLine("cloudSpeech")} onSeePlans={() => void seePlans()} />
          )}
          {isService(settings.engine) && <ServiceKey key={settings.engine} service={settings.engine} name={current?.name ?? settings.engine} saved={current?.ready ?? false} onChange={() => void getTranscription().catch(() => undefined)} />}
        </div>
        {!compact && (
        <Field
          label="Words to spell right"
          name="transcription-terms"
          placeholder="DenkoCut, Tauri, Kubernetes"
          autoComplete="off"
          spellCheck={false}
          value={terms}
          onChange={(e) => setTerms(e.target.value)}
          onBlur={() => {
            if (terms !== settings.terms.join(", ")) void save({ terms });
          }}
          hint={settings.engine.startsWith("parakeet") ? "Names and terms from your videos, separated by commas. Parakeet doesn't use them; the other engines do." : "Names and terms from your videos, separated by commas."}
        />
        )}
      </div>
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

const engineName = (id: SpeechEngine) => useTranscription.getState().settings?.engines.find((e) => e.id === id)?.name ?? id;

export function ModelDownload() {
  const downloading = useTranscription((s) => s.downloading);
  if (!downloading) return null;
  const doneOf = `${Math.floor(downloading.done / 1e6)} of ${Math.ceil(downloading.total / 1e6)} MB`;
  return (
    <div className="settings-download">
      <div className="settings-download-line">
        <span role="status">
          Downloading {engineName(downloading.engine)}: {doneOf}
        </span>
        <Button variant="ghost" disabled={downloading.stopping ? "Stopping…" : false} onClick={() => void stopDownload()}>
          Stop
        </Button>
      </div>
      <div
        className="settings-meter"
        role="progressbar"
        aria-label={`Downloading ${engineName(downloading.engine)}`}
        aria-valuemin={0}
        aria-valuemax={downloading.total}
        aria-valuenow={downloading.done}
        aria-valuetext={doneOf}
      >
        <span style={{ transform: `scaleX(${Math.min(1, downloading.done / downloading.total)})` }} />
      </div>
    </div>
  );
}

/**
 * Any download that's running shows here, whichever engine is chosen. Focus
 * moves to the next button when the one pressed goes away.
 */
function Model({ engine, removable = true }: { engine: Transcription["engines"][number]; removable?: boolean }) {
  const downloading = useTranscription((s) => s.downloading);
  const failed = useTranscription((s) => s.failed);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const model = engine.model;

  useEffect(() => {
    if (document.activeElement === document.body) box.current?.querySelector<HTMLButtonElement>("button")?.focus();
  }, [downloading?.engine, model?.found]);

  if (!model && !downloading) return null;
  const here = downloading?.engine === engine.id;

  return (
    <div className="settings-model" ref={box}>
      <ModelDownload />
      {model && !here && model.found && !removable && (
        <div className="ag-key-saved">
          <Icon name="check" size={14} />
          <span>Downloaded.</span>
        </div>
      )}
      {model && !here && model.removable && removable && (
        <div className="ag-key-saved">
          <Icon name="check" size={14} />
          <span>Downloaded ({mb(model.bytes)}).</span>
          <Button
            variant="ghost"
            disabled={removing ? "Removing…" : false}
            onClick={() => {
              setRemoving(true);
              removeModel(engine.id)
                .then(() => setRemoveError(null))
                .catch((e: unknown) => setRemoveError(`Couldn't remove it: ${errorText(e)}`))
                .finally(() => setRemoving(false));
            }}
          >
            Remove model
          </Button>
          {removeError && (
            <span className="field-error" role="alert">
              {removeError}
            </span>
          )}
        </div>
      )}
      {model && !here && !model.found && (
        <>
          {failed?.engine === engine.id &&
            (failed.stopped ? (
              <p className="field-hint">Stopped at {failed.stopped}.</p>
            ) : (
              <p className="field-error" role="alert">
                Couldn't download it: {failed.error}
              </p>
            ))}
          <div>
            <Button disabled={downloading ? `Wait for the ${engineName(downloading.engine)} download to finish.` : false} onClick={() => void downloadModel(engine.id, model.bytes)}>
              {failed?.engine !== engine.id ? `Download (${mb(model.bytes)})` : failed.stopped ? "Resume download" : "Download again"}
            </Button>
          </div>
        </>
      )}
      {model?.found && !engine.ready && engine.why && <p className="field-error">{engine.why}</p>}
    </div>
  );
}

function ServiceKey({ service, name, saved, onChange }: { service: SpeechService; name: string; saved: boolean; onChange: () => void }) {
  const [key, setKey] = useState("");
  const [visible, setVisible] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (saved) {
    return (
      <div className="ag-key-saved">
        <Icon name="check" size={14} />
        <span>{name} key saved in your system keychain.</span>
        <Button
          variant="ghost"
          disabled={working ? "Removing…" : false}
          onClick={() => {
            setWorking(true);
            clearApiKey(service)
              .then(onChange)
              .catch((e: unknown) => setError(`The keychain didn't remove it: ${errorText(e)}`))
              .finally(() => setWorking(false));
          }}
        >
          Remove key
        </Button>
        {error && (
          <span className="field-error" role="alert">
            {error}
          </span>
        )}
      </div>
    );
  }

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!key.trim()) {
      setError(`Paste your ${name} API key.`);
      return;
    }
    setWorking(true);
    saveApiKey(service, key.trim())
      .then(() => {
        setKey("");
        setError(null);
        onChange();
      })
      .catch((err: unknown) => setError(`The keychain didn't save it: ${errorText(err)}`))
      .finally(() => setWorking(false));
  };

  return (
    <form className="settings-key" onSubmit={submit}>
      <Field
        label={`${name} API key`}
        type={visible ? "text" : "password"}
        name={`${service}-key`}
        autoComplete="off"
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        value={key}
        onChange={(e) => setKey(e.target.value)}
        error={error}
        hint="Saved in your system keychain. Never written to the project."
        className="mono-input"
        trailing={
          <>
            <Tool label={visible ? "Hide the key" : "Show the key"} icon={visible ? "eyeOff" : "eye"} pressed={visible} onClick={() => setVisible((v) => !v)} />
            <Button type="submit" disabled={working ? "Saving…" : false}>
              Save key
            </Button>
          </>
        }
      />
    </form>
  );
}
