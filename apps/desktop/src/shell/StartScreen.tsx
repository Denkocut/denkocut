// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { cloud, useCloudSession } from "../cloud";
import { canUse } from "../cloud/rules";
import type { SyncedProject } from "../cloud/types";
import { inTauri } from "../lib/bridge";
import { baseName } from "../lib/format";
import { whenOpened } from "../lib/prefs";
import { downloadFromCloud, openFolder, openProject } from "../state/project";
import { useApp } from "../state/store";
import { Icon } from "../ui/Icon";
import { Logo } from "../ui/Logo";
import { MenuBar } from "../ui/Menu";
import { AccountButton } from "./Account";
import { SupportButton } from "./SupportButton";
import { buildMenus } from "./commands";
import { ProjectChoices } from "./NewProject";
import { StatusPill } from "./TopBar";

function useFolderDrop(onDrop: (path: string) => void): boolean {
  const [over, setOver] = useState(false);
  useEffect(() => {
    if (!inTauri) {
      return;
    }
    let stop: (() => void) | null = null;
    let cancelled = false;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const kind = event.payload.type;
        if (kind === "over" || kind === "enter") {
          setOver(true);
        } else if (kind === "leave") {
          setOver(false);
        } else {
          setOver(false);
          const first = event.payload.paths[0];
          if (first) {
            onDrop(first);
          }
        }
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
        } else {
          stop = unlisten;
        }
      });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, [onDrop]);
  return over;
}

const dropFolder = (path: string) => void openFolder(path);

function useFromCloud(recentFolders: string[]): SyncedProject[] {
  const session = useCloudSession();
  const allowed = canUse(session, "sync");
  const [projects, setProjects] = useState<SyncedProject[]>([]);
  useEffect(() => {
    if (!allowed) {
      setProjects([]);
      return;
    }
    let cancelled = false;
    cloud()
      .syncedProjects()
      .then((list) => !cancelled && setProjects(list.projects))
      // Nothing to offer when the cloud can't be reached; the rest of the screen works.
      .catch(() => !cancelled && setProjects([]));
    return () => {
      cancelled = true;
    };
  }, [allowed]);
  const here = new Set(recentFolders.map((f) => baseName(f).toLowerCase()));
  return projects.filter((p) => !here.has(p.key.toLowerCase()));
}

const download = (p: SyncedProject) => void downloadFromCloud(p);

export function StartScreen() {
  const recent = useApp((s) => s.recent);
  const busy = useApp((s) => s.busy);
  const error = useApp((s) => s.error);
  const over = useFolderDrop(dropFolder);
  const fromCloud = useFromCloud(recent.map((r) => r.path));

  return (
    <div className="start">
      <header className="topbar">
        <MenuBar menus={() => buildMenus(useApp.getState())} label="Main menu" />
        <SupportButton />
        <div className="topbar-spacer" />
        <StatusPill />
        <AccountButton />
      </header>
      <main className="start-main">
        <div className="start-inner start-enter">
          <Logo height={28} label="DenkoCut" className="start-logo" />
          <div>
            <h1 className="start-title">Start a new video</h1>
            <p className="start-lede">
              DenkoCut reads your clips where they are, transcribes them on this computer and suggests a first cut for you to review.
            </p>
          </div>
          <ProjectChoices disabled={busy !== null} />
          {error && (
            <p className="start-error" role="alert">
              {error}
            </p>
          )}
          <div className={over ? "start-drop over" : "start-drop"}>
            <Icon name="folder" size={16} />
            <span>
              <b>Or drop a folder here.</b> MP4, MOV, MKV or WebM.
            </span>
          </div>
          {recent.length > 0 && (
            <section aria-labelledby="recent-title">
              <h2 id="recent-title" className="start-section-title">
                Recent
              </h2>
              <ul className="recent-list">
                {recent.slice(0, 5).map((r) => (
                  <li key={r.path}>
                    <button
                      type="button"
                      className="recent-row"
                      aria-disabled={busy ? true : undefined}
                      onClick={() => {
                        if (!busy) void openProject(r.path);
                      }}
                    >
                      <Icon name="folder" />
                      <span className="recent-text">
                        <span className="recent-name">{r.name}</span>
                        <span className="recent-path">
                          <bdi>{r.path}</bdi>
                        </span>
                      </span>
                      <span className="recent-when">{whenOpened(r.openedAt)}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          )}
          {fromCloud.length > 0 && (
            <section aria-labelledby="cloud-title">
              <h2 id="cloud-title" className="start-section-title">
                From the cloud
              </h2>
              <ul className="recent-list">
                {fromCloud.slice(0, 5).map((p) => (
                  <li key={p.key}>
                    <button
                      type="button"
                      className="recent-row"
                      aria-disabled={busy ? true : undefined}
                      onClick={() => {
                        if (!busy) download(p);
                      }}
                    >
                      <Icon name="cloud" />
                      <span className="recent-text">
                        <span className="recent-name">{p.name}</span>
                        <span className="recent-path">
                          <bdi>{p.footage === 1 ? "1 footage file to download" : `${p.footage} footage files to download`}</bdi>
                        </span>
                      </span>
                      <span className="recent-when">{whenOpened(Date.parse(p.updated))}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          )}
          <p className="start-privacy">
            <Icon name="lock" size={14} />
            <span>Your footage stays on this computer. When you chat, the agent sends the transcript, your messages and, when it needs to see the picture, small stills to the AI you chose.</span>
          </p>
        </div>
      </main>
    </div>
  );
}
