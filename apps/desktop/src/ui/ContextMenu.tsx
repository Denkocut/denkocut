// SPDX-License-Identifier: AGPL-3.0-only
// Every entry is an action that can also be reached another way (a button, a
// key, a ⋯ menu), so the menu is a shortcut, never the only path.

import { useRef } from "react";
import { create } from "zustand";
import { Menu, type MenuEntry } from "./Menu";

interface Open {
  label: string;
  items: MenuEntry[];
  x: number;
  y: number;
  keyboard: boolean;
  /** Where focus goes back to when the menu closes with Escape or a choice. */
  returnTo: HTMLElement | null;
}

const useContextMenu = create<{ open: Open | null }>(() => ({ open: null }));

export const isMenuKey = (e: { key: string; shiftKey: boolean }) => e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey);

/**
 * Focus goes back to `back` when given (an element inside a focusable one, such
 * as a word in the transcript), else to that element.
 */
export function openContextMenu(label: string, items: MenuEntry[], from: { x: number; y: number } | Element, back?: HTMLElement | null): void {
  if (items.length === 0) return;
  const keyboard = from instanceof Element;
  const box = keyboard ? from.getBoundingClientRect() : null;
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const returnTo = back ?? (from instanceof HTMLElement ? from : focused);
  const x = box ? box.left + 8 : (from as { x: number }).x;
  const y = box ? box.bottom : (from as { y: number }).y;
  useContextMenu.setState({ open: { label, items, x, y, keyboard, returnTo } });
}

export function ContextMenuHost() {
  const open = useContextMenu((s) => s.open);
  const anchor = useRef<HTMLSpanElement>(null);
  // The last menu stays drawn while it fades out.
  const last = useRef<Open | null>(null);
  if (open) last.current = open;
  const shown = open ?? last.current;
  return (
    <>
      <span ref={anchor} className="ctx-anchor" style={shown ? { left: shown.x, top: shown.y } : undefined} aria-hidden="true" />
      <Menu
        open={open !== null}
        anchor={anchor}
        items={shown?.items ?? []}
        label={shown?.label ?? ""}
        openedWithKeyboard={shown?.keyboard}
        onClose={(how) => {
          const back = useContextMenu.getState().open?.returnTo;
          useContextMenu.setState({ open: null });
          if ((how === "escape" || how === "select") && back?.isConnected) back.focus({ preventScroll: true });
        }}
      />
    </>
  );
}
