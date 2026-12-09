// SPDX-License-Identifier: AGPL-3.0-only
// Drawn by writing to one element, so hovering never re-renders React. The
// tooltip is visual only: the control's own name and aria-keyshortcuts carry
// the same words for assistive technology.

import { useEffect, useRef } from "react";
import { place } from "./place";

const DELAY = 450;
const WARM = 300;

export function TooltipLayer() {
  const tipRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const tip = tipRef.current;
    if (!tip) {
      return;
    }
    let current: HTMLElement | null = null;
    let timer = 0;
    let warmUntil = 0;
    let visible = false;

    const render = (el: HTMLElement, instant: boolean) => {
      const text = el.dataset.tip ?? "";
      const keys = el.dataset.tipKeys;
      tip.replaceChildren();
      const span = document.createElement("span");
      span.className = "tip-text";
      span.textContent = text;
      tip.append(span);
      if (keys) {
        const kbd = document.createElement("kbd");
        kbd.textContent = keys;
        tip.append(kbd);
      }
      tip.classList.remove("on", "instant");
      tip.style.translate = "-9999px -9999px";
      tip.style.visibility = "hidden";
      const size = tip.getBoundingClientRect();
      const at = place(el.getBoundingClientRect(), { width: size.width, height: size.height }, "top", 8);
      tip.style.translate = `${Math.round(at.x)}px ${Math.round(at.y)}px`;
      tip.style.transformOrigin = at.origin;
      tip.style.visibility = "";
      // Restart the entrance only when this is the first tooltip in a while.
      // eslint-disable-next-line @typescript-eslint/no-meaningless-void-operator -- reading offsetWidth forces a reflow so the entrance restarts; void marks the read as wanted
      void tip.offsetWidth;
      tip.classList.add("on");
      if (instant) {
        tip.classList.add("instant");
      }
      visible = true;
    };

    const hide = () => {
      window.clearTimeout(timer);
      if (visible) {
        warmUntil = performance.now() + WARM;
      }
      visible = false;
      current = null;
      tip.classList.remove("on", "instant");
    };

    const show = (el: HTMLElement, viaKeyboard: boolean) => {
      if (!el.dataset.tip) {
        return;
      }
      window.clearTimeout(timer);
      current = el;
      const warm = visible || performance.now() < warmUntil;
      if (warm || viaKeyboard) {
        render(el, true);
        return;
      }
      timer = window.setTimeout(() => {
        if (current === el && el.isConnected) {
          render(el, false);
        }
      }, DELAY);
    };

    const onOver = (event: PointerEvent) => {
      if (event.pointerType === "touch") {
        return;
      }
      const target = event.target instanceof Element ? event.target.closest<HTMLElement>("[data-tip]") : null;
      if (target === current) {
        return;
      }
      if (!target) {
        hide();
        return;
      }
      if (visible) {
        warmUntil = performance.now() + WARM;
      }
      show(target, false);
    };
    const onFocus = (event: FocusEvent) => {
      const el = event.target instanceof HTMLElement ? event.target : null;
      if (el?.dataset.tip && el.matches(":focus-visible")) {
        show(el, true);
      }
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && visible) {
        hide();
      }
    };

    document.addEventListener("pointerover", onOver);
    document.addEventListener("pointerdown", hide, true);
    document.addEventListener("focusin", onFocus);
    document.addEventListener("focusout", hide);
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("scroll", hide, true);
    window.addEventListener("blur", hide);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("pointerover", onOver);
      document.removeEventListener("pointerdown", hide, true);
      document.removeEventListener("focusin", onFocus);
      document.removeEventListener("focusout", hide);
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("scroll", hide, true);
      window.removeEventListener("blur", hide);
    };
  }, []);

  return <div ref={tipRef} className="tip" aria-hidden="true" />;
}
