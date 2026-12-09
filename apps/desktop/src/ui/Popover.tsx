// SPDX-License-Identifier: AGPL-3.0-only

import { useLayoutEffect, useRef, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { place, type Side } from "./place";
import { usePresence } from "./presence";

export type Dismissal = "escape" | "outside";

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select, textarea, [tabindex]:not([tabindex="-1"])';

export function Popover({
  open,
  onClose,
  anchor,
  side = "bottom-end",
  labelledBy,
  label,
  width,
  id,
  className,
  children,
}: {
  open: boolean;
  onClose: (how: Dismissal) => void;
  anchor: RefObject<HTMLElement | null>;
  side?: Side;
  labelledBy?: string;
  label?: string;
  width?: number;
  id?: string;
  className?: string;
  children: ReactNode;
}) {
  const { mounted, leaving } = usePresence(open, 150);
  const ref = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    const el = ref.current;
    const trigger = anchor.current;
    if (!mounted || leaving || !el || !trigger) {
      return;
    }
    const position = () => {
      const at = place(trigger.getBoundingClientRect(), { width: el.offsetWidth, height: el.offsetHeight }, side, 8);
      el.style.translate = `${Math.round(at.x)}px ${Math.round(at.y)}px`;
      el.style.transformOrigin = at.origin;
    };
    position();
    const first = el.querySelector<HTMLElement>(FOCUSABLE);
    (first ?? el).focus({ preventScroll: true });

    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!el.contains(target) && !trigger.contains(target)) {
        closeRef.current("outside");
      }
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        closeRef.current("escape");
        trigger.focus();
      }
    };
    const onFocusOut = (event: FocusEvent) => {
      const next = event.relatedTarget as Node | null;
      if (next && !el.contains(next) && !trigger.contains(next)) {
        closeRef.current("outside");
      }
    };
    window.addEventListener("resize", position);
    document.addEventListener("pointerdown", onPointer, true);
    el.addEventListener("keydown", onKey);
    el.addEventListener("focusout", onFocusOut);
    return () => {
      window.removeEventListener("resize", position);
      document.removeEventListener("pointerdown", onPointer, true);
      el.removeEventListener("keydown", onKey);
      el.removeEventListener("focusout", onFocusOut);
    };
  }, [mounted, leaving, anchor, side]);

  if (!mounted) {
    return null;
  }
  return createPortal(
    <div
      ref={ref}
      id={id}
      role="dialog"
      aria-labelledby={labelledBy}
      aria-label={labelledBy ? undefined : label}
      tabIndex={-1}
      className={["popover", leaving ? "leaving" : "", className ?? ""].filter(Boolean).join(" ")}
      style={width ? { width } : undefined}
    >
      {children}
    </div>,
    document.body,
  );
}
