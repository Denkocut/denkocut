// SPDX-License-Identifier: AGPL-3.0-only
// The native <dialog>: showModal() makes the rest of the app inert and handles
// Escape.

import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Tool } from "./Button";
import { usePresence } from "./presence";

export function Dialog({
  open,
  onClose,
  title,
  description,
  width,
  footer,
  focus = "first",
  children,
  className,
  onBack,
  backLabel,
}: {
  open: boolean;
  /** Without it the dialog has no close button and Escape leaves it open. */
  onClose?: () => void;
  title: string;
  description?: ReactNode;
  width?: number;
  footer?: ReactNode;
  focus?: "first" | "title";
  children: ReactNode;
  className?: string;
  /** A step after the first: a back arrow before the title returns to the previous one. */
  onBack?: () => void;
  backLabel?: string;
}) {
  const { mounted, leaving } = usePresence(open, 150);
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const descId = useId();
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    const dialog = ref.current;
    if (!mounted || !dialog) {
      return;
    }
    const returnTo = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (!dialog.open) {
      dialog.showModal();
    }
    const body = dialog.querySelector<HTMLElement>(".dialog-body");
    const first = body?.querySelector<HTMLElement>("[data-autofocus]") ?? body?.querySelector<HTMLElement>(
      'input:not([disabled]):not([type="hidden"]), select, textarea, button:not([aria-disabled="true"]), [tabindex="0"]',
    );
    const heading = dialog.querySelector<HTMLElement>(".dialog-title");
    (focus === "title" || !first ? heading : first)?.focus({ preventScroll: true });

    const onCancel = (event: Event) => {
      event.preventDefault();
      closeRef.current?.();
    };
    // Chromium closes a dialog on a second Escape even when its cancel was prevented.
    const onClosed = () => {
      if (!closeRef.current && dialog.isConnected) dialog.showModal();
    };
    dialog.addEventListener("cancel", onCancel);
    dialog.addEventListener("close", onClosed);
    return () => {
      dialog.removeEventListener("cancel", onCancel);
      dialog.removeEventListener("close", onClosed);
      if (dialog.open) {
        dialog.close();
      }
      returnTo?.focus({ preventScroll: true });
    };
    // Opening and closing are the only events that matter here.
  }, [mounted, focus]);

  if (!mounted) {
    return null;
  }
  return createPortal(
    <dialog
      ref={ref}
      className={["dialog", leaving ? "leaving" : "", className ?? ""].filter(Boolean).join(" ")}
      aria-labelledby={titleId}
      aria-describedby={description ? descId : undefined}
      style={width ? { width: `min(${width}px, calc(100vw - 32px))` } : undefined}
    >
      <div className={onBack ? "dialog-head has-back" : "dialog-head"}>
        {onBack && <Tool label={backLabel ?? "Back"} icon="chevronLeft" onClick={onBack} />}
        <div className="dialog-head-text">
          <h2 id={titleId} className="dialog-title" tabIndex={-1}>
            {title}
          </h2>
          {description && (
            <p id={descId} className="dialog-desc">
              {description}
            </p>
          )}
        </div>
        {onClose && <Tool label="Close dialog" icon="close" onClick={onClose} />}
      </div>
      <div className="dialog-body scroll">{children}</div>
      {footer && <div className="dialog-foot">{footer}</div>}
    </dialog>,
    document.body,
  );
}

export function DialogStep({ step, direction, children }: { step: string; direction: "fwd" | "back"; children: ReactNode }) {
  return (
    <div key={step} className={`dialog-step ${direction}`}>
      {children}
    </div>
  );
}
