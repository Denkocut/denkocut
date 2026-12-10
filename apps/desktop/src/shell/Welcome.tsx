// Every step can be skipped; the study carries on if the person goes on
// before it ends.

import { useEffect, useRef, useState } from "react";
import { providerOf, type Runtime } from "../agent/agents";
import { AgentKindList } from "../agent/NewAgentDialog";
import { kindOf, type AgentKind } from "../agent/setup";
import { openDefaultAgentSetup, useAgent } from "../agent/store";
import wolfPlug from "../assets/wolf-plug.svg";
import wolfPlugged from "../assets/wolf-plugged.svg";
import wolfStudy from "../assets/wolf-study.svg";
import { ensureSpeechModel } from "../engine/transcription";
import { saveWelcomed, type DefaultAgent } from "../lib/prefs";
import { useApp } from "../state/store";
import { openPreferences, PreferencesText, usePreferencesText } from "../taste/PreferencesDialog";
import { emptyLink, LeftOutVideos, readySources, SourceList, sourcesProblem, StudyProgress, type Source } from "../taste/StudyParts";
import { study, toastWhenDone, useStudy } from "../taste/study";
import { errorText } from "../state/tasks";
import { Button } from "../ui/Button";
import { Logo } from "../ui/Logo";
import { MenuBar } from "../ui/Menu";
import { TranscriptionSettings } from "./TranscriptionSettings";
import { AccountButton } from "./Account";
import { buildMenus } from "./commands";

type Step = "agent" | "videos" | "study";

function kindOfRuntime(runtime: string): AgentKind | null {
  if (runtime === "claude-chat" || runtime === "claude-terminal") return "claude";
  if (runtime === "codex-chat" || runtime === "codex-terminal") return "codex";
  const provider = providerOf(runtime as Runtime);
  return provider ? kindOf(provider) : null;
}

/** Time to see "Connected" before step 2. */
const CONNECTED_BEAT_MS = 700;

export function connectedJustNow(before: DefaultAgent | null, after: DefaultAgent | null): boolean {
  return after !== null && after !== before && kindOfRuntime(after.runtime) !== null;
}

export function firstStep(studyIdle: boolean, preset: DefaultAgent | null): Step {
  if (!studyIdle) return "study";
  return preset && kindOfRuntime(preset.runtime) ? "videos" : "agent";
}

export function Welcome({ onDone }: { onDone: () => void }) {
  const [step, setStep] = useState<Step>(() => firstStep(useStudy.getState().phase === "idle", useAgent.getState().defaultAgent));
  const preset = useAgent((s) => s.defaultAgent);
  const connected = preset ? kindOfRuntime(preset.runtime) : null;
  const [sources, setSources] = useState<Source[]>([emptyLink()]);
  const phase = useStudy((s) => s.phase);
  const prefs = usePreferencesText(phase === "done");
  const [saveProblem, setSaveProblem] = useState<string | null>(null);
  const seen = useRef(preset);

  useEffect(() => {
    const before = seen.current;
    seen.current = preset;
    if (step !== "agent" || !connectedJustNow(before, preset)) return;
    const timer = window.setTimeout(() => setStep("videos"), CONNECTED_BEAT_MS);
    return () => window.clearTimeout(timer);
  }, [preset, step]);

  const finish = () => {
    saveWelcomed();
    // So the model is ready by the time the first folder opens.
    void ensureSpeechModel();
    onDone();
  };
  const inBackground = () => {
    toastWhenDone(openPreferences);
    finish();
  };
  const startEditing = async () => {
    if (prefs.changed) {
      try {
        await prefs.save();
      } catch (e) {
        setSaveProblem(errorText(e));
        return;
      }
    }
    finish();
  };
  const blocked = sourcesProblem(sources);

  return (
    <div className="start">
      <header className="topbar">
        <MenuBar menus={() => buildMenus(useApp.getState())} label="Main menu" />
        <div className="topbar-spacer" />
        <AccountButton />
      </header>
      <main className="start-main">
        {step === "agent" && (
          <div key="agent" className="start-inner start-enter">
            <Logo height={28} label="DenkoCut" className="start-logo" />
            <div className="wl-head">
              <div>
                <p className="wl-step">Step 1 of 2</p>
                <h1 className="start-title">Connect your AI agent</h1>
                <p className="start-lede">It edits your videos with you. First it can study a few you&rsquo;ve made, to learn how you like them edited.</p>
              </div>
              <div className={connected ? "wl-wolf is-plugged" : "wl-wolf"} aria-hidden="true">
                <img src={wolfPlug} alt="" />
                <img src={wolfPlugged} alt="" />
              </div>
            </div>
            <AgentKindList connected={connected} onPick={openDefaultAgentSetup} />
            <div className="start-actions">
              <Button variant="primary" size="large" disabled={connected ? false : "Connect an agent first"} onClick={() => setStep("videos")}>
                Continue
              </Button>
              <Button variant="ghost" size="large" onClick={finish}>
                Set up later
              </Button>
            </div>
          </div>
        )}

        {step === "videos" && (
          <div key="videos" className="start-inner start-enter">
            <div className="wl-head">
              <div>
                <p className="wl-step">Step 2 of 2</p>
                <h1 className="start-title">Show your agent how you edit</h1>
                <p className="start-lede">
                  Add YouTube links to videos you&rsquo;ve edited, or choose the files. Your agent studies their pace, cuts, captions and sound, and writes editing preferences it follows on every video.
                </p>
              </div>
              <img className="wl-wolf-still" src={wolfStudy} alt="" />
            </div>
            <div className="wl-form">
              <SourceList items={sources} onChange={setSources} autoFocus />
              <TranscriptionSettings open compact />
            </div>
            <div className="start-actions">
              <Button
                variant="primary"
                size="large"
                disabled={blocked}
                onClick={() => {
                  void study(readySources(sources));
                  setStep("study");
                }}
              >
                Study my videos
              </Button>
              <Button variant="ghost" size="large" onClick={() => setStep("agent")}>
                Back
              </Button>
              <Button variant="ghost" size="large" onClick={finish}>
                Skip for now
              </Button>
            </div>
          </div>
        )}

        {step === "study" && (
          <div key="study" className="start-inner start-enter">
            <div>
              <h1 className="start-title">{phase === "done" ? "Your editing preferences" : "Studying your videos"}</h1>
              {phase === "done" && <p className="start-lede">Change anything that isn&rsquo;t right. You can find them later in the Edit menu.</p>}
            </div>
            {phase === "done" ? (
              <>
                <PreferencesText value={prefs.text} onChange={prefs.setText} />
                <LeftOutVideos />
              </>
            ) : (
              <StudyProgress />
            )}
            {saveProblem && (
              <p className="start-error" role="alert">
                {saveProblem}
              </p>
            )}
            <div className="start-actions">
              {phase === "done" ? (
                <Button variant="primary" size="large" onClick={() => void startEditing()}>
                  Start editing
                </Button>
              ) : phase === "videos" || phase === "writing" ? (
                <Button size="large" onClick={inBackground}>
                  Continue while it works
                </Button>
              ) : (
                <>
                  <Button size="large" onClick={() => setStep("videos")}>
                    Change the videos
                  </Button>
                  <Button variant="ghost" size="large" onClick={finish}>
                    Skip for now
                  </Button>
                </>
              )}
            </div>
          </div>
        )}
      </main>
    </div>
  );
}
