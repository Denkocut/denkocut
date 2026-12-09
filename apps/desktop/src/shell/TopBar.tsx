// SPDX-License-Identifier: AGPL-3.0-only

import { openNewAgent, useAgent } from "../agent/store";
import { PresenceAvatars } from "../cloud/PresenceAvatars";
import { useApp } from "../state/store";
import { transcribeOrder } from "../state/transcribeOrder";
import { Spinner } from "../ui/bits";
import { Button } from "../ui/Button";
import { MenuBar } from "../ui/Menu";
import { buildMenus, exportUnavailable } from "./commands";
import { AccountButton } from "./Account";
import { ShareButton } from "./ShareDialog";
import { SupportButton } from "./SupportButton";

/** An engine progress line with each path cut to its file name: "Reading audio levels of part-1.mkv ...". */
const fileNames = (line: string) => line.replace(/[A-Za-z]:\\(?:[^\\\n]+\\)+/g, "").replace(/(?:\/[^/\n]+)+\//g, "");

/** A progress line that ends in how far it's got ("Rendering: 42%") as its step and the percent; others have no percent. */
export function stepOf(line: string): { text: string; percent: number | null } {
  const m = /^(.+?):?\s+(\d{1,3})%$/.exec(line.trim());
  return m ? { text: m[1]!, percent: Math.min(100, Number(m[2]!)) } : { text: line, percent: null };
}

/**
 * Shows after 400 ms, so quick changes don't flash it. Only the step's name is
 * announced, not every percent. Pausing background transcripts lets the one
 * running finish, and no other starts until Resume.
 */
export function StatusPill() {
  const busy = useApp((s) => s.busy);
  const progress = useApp((s) => s.progress);
  const sharing = useApp((s) => s.sharing ?? s.syncing);
  const transcribing = useApp((s) => s.transcribingInBackground);
  const paused = useApp((s) => s.transcriptsPaused);
  const waiting = useApp((s) => paused && transcribeOrder(s.status?.clips ?? [], null).length > 0);
  const step = useApp((s) => s.backgroundStep);
  const transcripts = transcribing ? (paused ? "Finishing this transcript" : "Transcribing") : waiting ? "Transcripts paused" : null;
  const background = [transcripts, step].filter(Boolean).join(" · ");
  const working = busy && progress ? stepOf(fileNames(progress)) : null;
  const percent = working?.percent ?? null;
  const text = busy ? (working ? working.text : `${busy}…`) : sharing || background;
  const control = !busy && !sharing && transcripts;
  return (
    <div className="status-slot">
      {/* Always there, so a screen reader hears it change; the pill is drawn only with something to say. */}
      <div className={text ? "pill" : "pill-none"}>
        {text && percent === null && (transcripts !== "Transcripts paused" || step) && <Spinner small />}
        <span className="pill-text" role="status" aria-live="polite">
          {text}
        </span>
        {percent !== null && (
          <>
            {/* Keyed by the step, so the next step's bar starts empty instead of sliding back. */}
            <span key={text} className="settings-meter pill-meter" role="progressbar" aria-label={text} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
              <span style={{ transform: `scaleX(${percent / 100})` }} />
            </span>
            <span className="pill-percent" aria-hidden="true">
              {percent}%
            </span>
          </>
        )}
        {control && (
          <button type="button" className="linkbtn pill-action" aria-label={paused ? "Resume transcribing" : "Pause transcribing"} onClick={() => useApp.setState({ transcriptsPaused: !paused })}>
            {paused ? "Resume" : "Pause"}
          </button>
        )}
      </div>
    </div>
  );
}

function ExportButton() {
  const blocked = useApp(exportUnavailable);
  return (
    <Button icon="export" keys="Mod+M" disabled={blocked} aria-haspopup="dialog" onClick={() => useApp.getState().openDialog("export")}>
      Export
    </Button>
  );
}

/** Adds an agent from anywhere, also while the agent column is hidden. */
function AgentsButton() {
  const count = useAgent((s) => s.agents?.length ?? 0);
  const working = useAgent((s) => Object.keys(s.runs).length);
  const label = `Agents${count > 1 ? `, ${count} on this video` : ""}${working > 0 ? `, ${working} working` : ""}. Add an agent`;
  return (
    <Button variant="ghost" icon="robot" className="agents-btn" aria-label={label} aria-haspopup="dialog" data-tip="Add an agent" onClick={() => openNewAgent()}>
      Agents
      {count > 1 && (
        <span className="agents-count" aria-hidden="true">
          {count}
        </span>
      )}
    </Button>
  );
}

const menus = () => buildMenus(useApp.getState());

export function TopBar() {
  const project = useApp((s) => s.project);
  return (
    <header className="topbar">
      {project && <h1 className="sr-only">{project.name}</h1>}
      <MenuBar menus={menus} label="Main menu" />
      <SupportButton />
      <div className="topbar-spacer" />
      <StatusPill />
      {project && <PresenceAvatars />}
      {project && <AgentsButton />}
      {project && <ShareButton />}
      {project && <ExportButton />}
      <AccountButton />
    </header>
  );
}
