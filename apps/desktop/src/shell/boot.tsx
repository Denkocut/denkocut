// SPDX-License-Identifier: AGPL-3.0-only

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist-mono";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/ui.css";
import "../styles/shell.css";
import "../styles/panels.css";
import "../styles/timeline.css";
import "../styles/transcript.css";
import { applyThemeChoice } from "../state/theme";
import { useApp } from "../state/store";
import { Root } from "./Root";
import { growTextBoxes } from "../lib/growText";

export async function boot(element: HTMLElement): Promise<void> {
  applyThemeChoice(useApp.getState().theme);
  growTextBoxes();
  const App = import.meta.env.DEV && new URLSearchParams(window.location.search).has("parts") ? (await import("../dev/parts")).PartsPage : Root;
  createRoot(element).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
