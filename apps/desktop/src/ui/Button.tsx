// SPDX-License-Identifier: AGPL-3.0-only
// A control that can't be used right now stays focusable (aria-disabled) and its
// tooltip says why; it never scales on press.

import { forwardRef, type ButtonHTMLAttributes, type MouseEvent, type ReactNode } from "react";
import { Icon, type IconName } from "./Icon";
import { ariaKeys, keyLabel } from "./keys";

/** false, true, or the reason it can't be used, which the tooltip shows. */
export type Unavailable = boolean | string;

type Base = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "disabled" | "children"> & {
  disabled?: Unavailable;
  /** Shortcut written as "Mod+M"; shown in the tooltip and announced. */
  keys?: string;
};

function guard(disabled: Unavailable | undefined, onClick: ButtonHTMLAttributes<HTMLButtonElement>["onClick"]) {
  return (event: MouseEvent<HTMLButtonElement>) => {
    if (disabled) {
      event.preventDefault();
      return;
    }
    onClick?.(event);
  };
}

function tipFor(label: string | undefined, disabled: Unavailable | undefined): string | undefined {
  if (typeof disabled === "string") {
    return label ? `${label}. ${disabled}` : disabled;
  }
  return label;
}

export const Button = forwardRef<
  HTMLButtonElement,
  Base & {
    variant?: "default" | "primary" | "ghost" | "danger" | "plan";
    size?: "default" | "large";
    icon?: IconName;
    children: ReactNode;
  }
>(function Button({ variant = "default", size = "default", icon, children, disabled, keys, className, onClick, ...rest }, ref) {
  const cls = ["btn", variant !== "default" ? variant : "", size === "large" ? "large" : "", icon ? "has-icon" : "", className ?? ""]
    .filter(Boolean)
    .join(" ");
  const tip = typeof disabled === "string" ? disabled : undefined;
  return (
    <button
      ref={ref}
      type="button"
      className={cls}
      aria-disabled={disabled ? true : undefined}
      aria-keyshortcuts={keys ? ariaKeys(keys) : undefined}
      data-tip={tip}
      data-tip-keys={keys ? keyLabel(keys) : undefined}
      onClick={guard(disabled, onClick)}
      {...rest}
    >
      {rest["aria-busy"] === true ? <span className="spinner sm" aria-hidden="true" /> : icon && <Icon name={icon} />}
      {children}
    </button>
  );
});

export const Tool = forwardRef<
  HTMLButtonElement,
  Base & {
    label: string;
    icon: IconName;
    pressed?: boolean;
    danger?: boolean;
    variant?: "tool" | "ghost";
  }
>(function Tool({ label, icon, pressed, danger, disabled, keys, className, onClick, variant = "tool", ...rest }, ref) {
  const cls = [variant === "ghost" ? "btn ghost icon-only" : "tool", danger ? "danger" : "", className ?? ""].filter(Boolean).join(" ");
  return (
    <button
      ref={ref}
      type="button"
      className={cls}
      aria-label={label}
      aria-pressed={pressed}
      aria-disabled={disabled ? true : undefined}
      aria-keyshortcuts={keys ? ariaKeys(keys) : undefined}
      data-tip={tipFor(label, disabled)}
      data-tip-keys={keys ? keyLabel(keys) : undefined}
      onClick={guard(disabled, onClick)}
      {...rest}
    >
      <Icon name={icon} />
    </button>
  );
});

export function Kbd({ keys }: { keys: string }) {
  return <kbd className="key">{keyLabel(keys)}</kbd>;
}
