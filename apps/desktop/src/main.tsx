// SPDX-License-Identifier: AGPL-3.0-only
// ?parts (dev only) shows every shared part instead.
// If the app's code fails to load (in development, Vite rebuilding its
// dependency cache mid-load does this), reload once; if it fails again,
// show the error instead of a blank window.

const RELOADED_KEY = "denkocut:boot-reloaded";

const root = document.getElementById("root");
if (root) {
  import("./shell/boot")
    .then(async (m) => {
      await m.boot(root);
      sessionStorage.removeItem(RELOADED_KEY);
    })
    .catch((error: unknown) => {
      console.error(error);
      if (!sessionStorage.getItem(RELOADED_KEY)) {
        sessionStorage.setItem(RELOADED_KEY, "1");
        location.reload();
        return;
      }
      sessionStorage.removeItem(RELOADED_KEY);
      showBootError(root, error);
    });
}

// The app's styles load with its code, so this page styles itself and follows
// the system theme through CSS system colours.
function showBootError(root: HTMLElement, error: unknown) {
  document.documentElement.style.colorScheme = "light dark";
  document.body.style.cssText = "margin:0;background:Canvas;color:CanvasText";
  const main = document.createElement("main");
  main.style.cssText = "max-width:60ch;margin:20vh auto 0;padding:0 16px;font:0.875rem/1.5 system-ui,sans-serif";
  const title = Object.assign(document.createElement("h1"), { textContent: "DenkoCut couldn’t start" });
  title.style.cssText = "margin:0 0 8px;font-size:1.25rem;font-weight:600;line-height:1.3";
  const body = Object.assign(document.createElement("p"), { textContent: "The app’s code didn’t load. Reload to try again." });
  body.style.margin = "0 0 12px";
  const detail = Object.assign(document.createElement("pre"), { textContent: String(error) });
  detail.style.cssText = "margin:0 0 16px;font:0.75rem/1.5 ui-monospace,monospace;white-space:pre-wrap;overflow-wrap:anywhere";
  const reload = Object.assign(document.createElement("button"), { type: "button", textContent: "Reload" });
  reload.addEventListener("click", () => location.reload());
  main.append(title, body, detail, reload);
  root.replaceChildren(main);
  reload.focus();
}
