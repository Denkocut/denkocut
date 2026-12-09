// SPDX-License-Identifier: AGPL-3.0-only
// The splitters write sizes straight to the grid while dragging (no React
// re-render per pointer move) and save the size once the drag ends.

import { useCallback, useEffect, useRef, useState } from "react";
import { SIZE_LIMITS, type Sizes } from "../state/prefs";
import { useApp } from "../state/store";
import { Splitter } from "../ui/Splitter";
import { AgentColumn } from "./AgentColumn";
import { Rail } from "./Rail";
import { SidePanel } from "./SidePanel";
import { StageFrame } from "./StageFrame";
import { Timeline } from "../timeline/Timeline";
import { TopBar } from "./TopBar";

const STAGE_MIN = 240;

function columns(sizes: Sizes, agentHidden: boolean): string {
  return `var(--rail-w) ${sizes.side}px minmax(0, 1fr) ${agentHidden ? 0 : sizes.agent}px`;
}

function useTimelineMax(): number {
  const compute = () => Math.max(SIZE_LIMITS.timeline.min, Math.min(SIZE_LIMITS.timeline.max, window.innerHeight - 44 - STAGE_MIN));
  const [max, setMax] = useState(compute);
  useEffect(() => {
    const onResize = () => setMax(compute());
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return max;
}

export function Workspace() {
  const sizes = useApp((s) => s.sizes);
  const agentHidden = useApp((s) => s.agentHidden);
  const gridRef = useRef<HTMLDivElement>(null);
  const timelineMax = useTimelineMax();
  const timeline = Math.min(sizes.timeline, timelineMax);

  // Toasts sit just above the timeline (styles/ui.css reads this).
  useEffect(() => {
    document.documentElement.style.setProperty("--timeline-h", `${timeline}px`);
  }, [timeline]);

  const live = useCallback(
    (key: keyof Sizes) => (value: number) => {
      const grid = gridRef.current;
      if (!grid) {
        return;
      }
      const next = { ...useApp.getState().sizes, [key]: value };
      if (key === "timeline") {
        grid.style.gridTemplateRows = `minmax(0, 1fr) ${value}px`;
        document.documentElement.style.setProperty("--timeline-h", `${value}px`);
      } else {
        grid.style.gridTemplateColumns = columns(next, useApp.getState().agentHidden);
      }
    },
    [],
  );
  const commit = useCallback((key: keyof Sizes) => (value: number) => useApp.getState().setView({ sizes: { ...useApp.getState().sizes, [key]: value } }), []);

  return (
    <div className="workspace">
      <TopBar />
      <div
        ref={gridRef}
        className={agentHidden ? "shell no-agent" : "shell"}
        style={{ gridTemplateColumns: columns(sizes, agentHidden), gridTemplateRows: `minmax(0, 1fr) ${timeline}px` }}
      >
        <Rail />
        <section className="col-panel" role="tabpanel" id="side-panel" aria-labelledby="side-panel-title">
          <Splitter
            label="Resize side panel"
            orientation="vertical"
            edge="right"
            value={sizes.side}
            {...SIZE_LIMITS.side}
            defaultValue={SIZE_LIMITS.side.default}
            onLive={live("side")}
            onCommit={commit("side")}
          />
          <SidePanel />
        </section>
        <main className="col-preview" aria-label="Preview">
          <StageFrame />
        </main>
        <section className="col-tracks" aria-label="Timeline">
          <Splitter
            label="Resize timeline"
            orientation="horizontal"
            edge="top"
            invert
            value={timeline}
            min={SIZE_LIMITS.timeline.min}
            max={timelineMax}
            defaultValue={SIZE_LIMITS.timeline.default}
            onLive={live("timeline")}
            onCommit={commit("timeline")}
          />
          <Timeline />
        </section>
        {!agentHidden && (
          <aside className="col-agent" aria-label="Agent">
            <Splitter
              label="Resize agent column"
              orientation="vertical"
              edge="left"
              invert
              value={sizes.agent}
              {...SIZE_LIMITS.agent}
              defaultValue={SIZE_LIMITS.agent.default}
              onLive={live("agent")}
              onCommit={commit("agent")}
            />
            <AgentColumn />
          </aside>
        )}
      </div>
    </div>
  );
}
