// SPDX-License-Identifier: AGPL-3.0-only
// The live region exists before any text arrives, so every toast is announced.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { create } from "zustand";
import { Button, Tool } from "./Button";

export interface ToastSpec {
  text: string;
  action?: { label: string; run: () => void };
  /** Errors stay until dismissed. */
  sticky?: boolean;
}

interface ToastState {
  current: (ToastSpec & { key: number }) | null;
  show: (toast: ToastSpec) => void;
  dismiss: (key?: number) => void;
}

let nextKey = 1;

export const useToasts = create<ToastState>((set, get) => ({
  current: null,
  show: (toast) => set({ current: { ...toast, key: nextKey++ } }),
  dismiss: (key) => {
    const now = get().current;
    if (now && (key === undefined || now.key === key)) {
      set({ current: null });
    }
  },
}));

export function toast(spec: ToastSpec): void {
  useToasts.getState().show(spec);
}

const PLAIN_MS = 5000;
/** A toast with an action stays longer, then goes too: Undo is always in the Edit menu and on Ctrl+Z. */
const ACTION_MS = 8000;

export function ToastRegion() {
  const current = useToasts((s) => s.current);
  const dismiss = useToasts((s) => s.dismiss);
  const [shown, setShown] = useState(current);
  const [leaving, setLeaving] = useState(false);
  const paused = useRef(false);

  useEffect(() => {
    if (current) {
      setShown(current);
      setLeaving(false);
      return;
    }
    if (!shown) {
      return;
    }
    setLeaving(true);
    const timer = window.setTimeout(() => {
      setShown(null);
      setLeaving(false);
    }, 150);
    return () => window.clearTimeout(timer);
  }, [current, shown]);

  useEffect(() => {
    if (!current || current.sticky) {
      return;
    }
    let left = current.action ? ACTION_MS : PLAIN_MS;
    const tick = window.setInterval(() => {
      if (!paused.current) {
        left -= 250;
      }
      if (left <= 0) {
        dismiss(current.key);
      }
    }, 250);
    return () => window.clearInterval(tick);
  }, [current, dismiss]);

  // The play controls float with the window's shape, so the toast is placed above them when it shows.
  const [lift, setLift] = useState<number | null>(null);
  useLayoutEffect(() => {
    if (!shown) return;
    const bar = document.querySelector(".transport-bar")?.getBoundingClientRect();
    setLift(bar && bar.height > 0 ? window.innerHeight - bar.top + 12 : null);
  }, [shown]);

  return (
    <div className="toast-region" role="status" aria-live="polite" style={lift === null ? undefined : { bottom: lift }}>
      {shown && (
        <div
          key={shown.key}
          className={leaving ? "toast leaving" : "toast"}
          onPointerEnter={() => (paused.current = true)}
          onPointerLeave={() => (paused.current = false)}
          onFocus={() => (paused.current = true)}
          onBlur={() => (paused.current = false)}
        >
          <span className="toast-text">{shown.text}</span>
          {shown.action && (
            <Button
              onClick={() => {
                dismiss(shown.key);
                shown.action?.run();
              }}
            >
              {shown.action.label}
            </Button>
          )}
          <Tool label="Dismiss" icon="close" onClick={() => dismiss(shown.key)} />
        </div>
      )}
    </div>
  );
}
