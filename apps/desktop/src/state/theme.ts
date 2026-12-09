// SPDX-License-Identifier: AGPL-3.0-only
// Switching turns every transition off for one frame, so the colours change at
// once instead of smearing.

import type { ThemeChoice } from "./prefs";

const lightQuery = () => window.matchMedia("(prefers-color-scheme: light)");

export function resolveTheme(choice: ThemeChoice): "dark" | "light" {
  if (choice === "system") {
    return lightQuery().matches ? "light" : "dark";
  }
  return choice;
}

function paint(theme: "dark" | "light"): void {
  const root = document.documentElement;
  const light = theme === "light";
  if (root.classList.contains("theme-light") === light && root.classList.contains("app")) {
    return;
  }
  root.classList.add("theme-switching", "app");
  root.classList.toggle("theme-light", light);
  // Force the new colours to apply with transitions off, then restore them.
  // eslint-disable-next-line @typescript-eslint/no-meaningless-void-operator -- reading offsetHeight forces the style flush; void marks the read as wanted
  void root.offsetHeight;
  requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("theme-switching")));
}

/** Returns a function that stops following the system. */
export function applyThemeChoice(choice: ThemeChoice): () => void {
  paint(resolveTheme(choice));
  if (choice !== "system") {
    return () => {};
  }
  const query = lightQuery();
  const onChange = () => paint(query.matches ? "light" : "dark");
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}
