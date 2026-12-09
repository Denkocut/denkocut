// SPDX-License-Identifier: AGPL-3.0-only
// Menus follow the ARIA menu and menubar patterns. They're opened many times a
// day, so they appear instantly and only fade on the way out.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import type { Unavailable } from "./Button";
import { Icon } from "./Icon";
import { ariaKeys, keyLabel } from "./keys";
import { place, type Side } from "./place";
import { usePresence } from "./presence";

export interface MenuRich {
  lead?: ReactNode;
  detail?: string;
  trail?: string;
}

export type MenuEntry =
  | ({ kind: "item"; id: string; label: string; keys?: string; disabled?: Unavailable; onSelect: () => void } & MenuRich)
  | ({ kind: "check" | "radio"; id: string; label: string; keys?: string; checked: boolean; disabled?: Unavailable; onSelect: () => void } & MenuRich)
  | { kind: "submenu"; id: string; label: string; disabled?: Unavailable; items: MenuEntry[] }
  | { kind: "separator" }
  | { kind: "group"; label: string };

/** Why a menu closed: a choice, Escape (focus returns to the trigger), Tab, a press outside, or Left out of a submenu. */
export type MenuClose = "select" | "escape" | "tab" | "outside" | "back";
type Focus = "first" | "last" | "none";

const interactive = (e: MenuEntry): e is Extract<MenuEntry, { id: string }> => e.kind !== "separator" && e.kind !== "group";

function MenuList({
  items,
  label,
  focus,
  onClose,
  onSideways,
  isSubmenu,
}: {
  items: MenuEntry[];
  label: string;
  focus: Focus;
  onClose: (how: MenuClose) => void;
  onSideways?: (direction: 1 | -1) => void;
  isSubmenu?: boolean;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [sub, setSub] = useState<{ index: number; focus: Focus } | null>(null);

  const enabled = items.map((e, i) => (interactive(e) && !e.disabled ? i : -1)).filter((i) => i >= 0);
  const focusAt = useCallback((i: number) => itemRefs.current[i]?.focus({ preventScroll: false }), []);

  useLayoutEffect(() => {
    if (focus === "first" && enabled.length > 0) {
      focusAt(enabled[0]!);
    } else if (focus === "last" && enabled.length > 0) {
      focusAt(enabled[enabled.length - 1]!);
    } else {
      listRef.current?.focus({ preventScroll: true });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- initial focus only: re-running on a new items array would steal focus back to the first item
  }, []);

  const current = () => itemRefs.current.findIndex((el) => el === document.activeElement);

  const step = (delta: 1 | -1) => {
    if (enabled.length === 0) {
      return;
    }
    const at = current();
    const pos = enabled.indexOf(at);
    const next = pos < 0 ? (delta === 1 ? 0 : enabled.length - 1) : (pos + delta + enabled.length) % enabled.length;
    focusAt(enabled[next]!);
  };

  const choose = (index: number, viaKeyboard: boolean) => {
    const entry = items[index];
    if (!entry || !interactive(entry) || entry.disabled) {
      return;
    }
    if (entry.kind === "submenu") {
      setSub({ index, focus: viaKeyboard ? "first" : "none" });
      return;
    }
    onClose("select");
    entry.onSelect();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const at = current();
    const entry = at >= 0 ? items[at] : undefined;
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        step(1);
        return;
      case "ArrowUp":
        event.preventDefault();
        step(-1);
        return;
      case "Home":
        event.preventDefault();
        if (enabled.length) focusAt(enabled[0]!);
        return;
      case "End":
        event.preventDefault();
        if (enabled.length) focusAt(enabled[enabled.length - 1]!);
        return;
      case "Enter":
      case " ":
        event.preventDefault();
        if (at >= 0) choose(at, true);
        return;
      case "ArrowRight":
        event.preventDefault();
        if (entry && entry.kind === "submenu" && !entry.disabled) {
          setSub({ index: at, focus: "first" });
        } else {
          onSideways?.(1);
        }
        return;
      case "ArrowLeft":
        event.preventDefault();
        if (isSubmenu) {
          onClose("back");
        } else {
          onSideways?.(-1);
        }
        return;
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        onClose(isSubmenu ? "back" : "escape");
        return;
      case "Tab":
        onClose("tab");
        return;
      default:
        if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
          const ch = event.key.toLowerCase();
          const start = enabled.indexOf(at);
          const order = [...enabled.slice(start + 1), ...enabled.slice(0, start + 1)];
          const hit = order.find((i) => {
            const e = items[i]!;
            return interactive(e) && e.label.toLowerCase().startsWith(ch);
          });
          if (hit !== undefined) {
            focusAt(hit);
          }
        }
    }
  };

  const subEntry = sub ? items[sub.index] : undefined;

  return (
    <div ref={listRef} role="menu" aria-label={label} tabIndex={-1} className="menu-list" onKeyDown={onKeyDown}>
      {items.map((entry, i) => {
        if (entry.kind === "separator") {
          return <div key={`sep-${i}`} className="menu-sep" role="separator" />;
        }
        if (entry.kind === "group") {
          return (
            <div key={`group-${i}`} className="menu-group" role="presentation">
              {entry.label}
            </div>
          );
        }
        const role = entry.kind === "check" ? "menuitemcheckbox" : entry.kind === "radio" ? "menuitemradio" : "menuitem";
        const checked = entry.kind === "check" || entry.kind === "radio" ? entry.checked : undefined;
        const keys = entry.kind !== "submenu" ? entry.keys : undefined;
        const rich = entry.kind !== "submenu" && (entry.lead !== undefined || entry.detail !== undefined) ? entry : null;
        return (
          <button
            key={entry.id}
            ref={(el) => {
              itemRefs.current[i] = el;
            }}
            type="button"
            role={role}
            tabIndex={-1}
            className={["menu-item", sub?.index === i ? "open" : "", rich ? "rich" : ""].filter(Boolean).join(" ")}
            aria-checked={checked}
            aria-disabled={entry.disabled ? true : undefined}
            aria-haspopup={entry.kind === "submenu" ? "menu" : undefined}
            aria-expanded={entry.kind === "submenu" ? sub?.index === i : undefined}
            aria-keyshortcuts={keys ? ariaKeys(keys) : undefined}
            data-tip={typeof entry.disabled === "string" ? entry.disabled : undefined}
            onClick={(e) => choose(i, e.detail === 0)}
            onPointerEnter={(e) => {
              if (e.pointerType === "mouse") {
                e.currentTarget.focus({ preventScroll: true });
                if (entry.kind === "submenu" && !entry.disabled) {
                  setSub({ index: i, focus: "none" });
                } else if (sub) {
                  setSub(null);
                }
              }
            }}
          >
            <span className="menu-check" aria-hidden="true">
              {checked && <Icon name="check" size={14} />}
            </span>
            {rich?.lead}
            {rich ? (
              <span className="menu-text">
                <span className="menu-label">{entry.label}</span>
                {rich.detail && <span className="menu-detail">{rich.detail}</span>}
              </span>
            ) : (
              <span className="menu-label">{entry.label}</span>
            )}
            {entry.kind !== "submenu" && entry.trail && <span className="menu-trail">{entry.trail}</span>}
            {keys && <span className="menu-keys">{keyLabel(keys)}</span>}
            {entry.kind === "submenu" && <Icon name="chevronRight" size={12} className="menu-more" />}
          </button>
        );
      })}
      {subEntry && subEntry.kind === "submenu" && sub && (
        <MenuPopup
          anchorEl={itemRefs.current[sub.index] ?? null}
          side="right-start"
          items={subEntry.items}
          label={subEntry.label}
          focus={sub.focus}
          isSubmenu
          onClose={(how) => {
            const back = itemRefs.current[sub.index];
            setSub(null);
            if (how === "back") {
              back?.focus();
            } else {
              onClose(how);
            }
          }}
        />
      )}
    </div>
  );
}

function MenuPopup({
  anchorEl,
  side,
  items,
  label,
  focus,
  onClose,
  onSideways,
  isSubmenu,
  leaving,
  within,
}: {
  anchorEl: HTMLElement | null;
  side: Side;
  items: MenuEntry[];
  label: string;
  focus: Focus;
  onClose: (how: MenuClose) => void;
  onSideways?: (direction: 1 | -1) => void;
  isSubmenu?: boolean;
  leaving?: boolean;
  within?: HTMLElement | null;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // Items that arrive while it's open (a list being read) change its size,
  // so it's placed again: flipped, shifted and kept inside the window.
  const shape = items.map((i) => ("id" in i ? `${i.id}:${"detail" in i ? (i.detail ?? "") : ""}` : i.kind)).join("|");
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !anchorEl) {
      return;
    }
    if (within) {
      const box = within.getBoundingClientRect();
      el.style.minWidth = "0";
      el.style.width = `${Math.round(box.width - 16)}px`;
      el.style.maxHeight = `${Math.round(box.bottom - anchorEl.getBoundingClientRect().bottom - 14)}px`;
      el.style.translate = `${Math.round(box.left + 8)}px ${Math.round(anchorEl.getBoundingClientRect().bottom + 6)}px`;
      el.style.transformOrigin = "top left";
      return;
    }
    const at = place(anchorEl.getBoundingClientRect(), { width: el.offsetWidth, height: el.offsetHeight }, side, isSubmenu ? 2 : 6);
    el.style.translate = `${Math.round(at.x)}px ${Math.round(at.y)}px`;
    el.style.transformOrigin = at.origin;
  }, [anchorEl, side, isSubmenu, within, shape]);

  return createPortal(
    <div ref={ref} className={leaving ? "menu leaving" : "menu"} data-menu-popup="">
      <MenuList items={items} label={label} focus={focus} onClose={onClose} onSideways={onSideways} isSubmenu={isSubmenu} />
    </div>,
    document.body,
  );
}

function useOutside(active: boolean, inside: () => (HTMLElement | null)[], onOutside: () => void) {
  const outsideRef = useRef(onOutside);
  outsideRef.current = onOutside;
  const insideRef = useRef(inside);
  insideRef.current = inside;
  useEffect(() => {
    if (!active) {
      return;
    }
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node;
      if (insideRef.current().some((el) => el?.contains(target))) {
        return;
      }
      if (target instanceof Element && target.closest("[data-menu-popup]")) {
        return;
      }
      outsideRef.current();
    };
    document.addEventListener("pointerdown", onPointer, true);
    return () => document.removeEventListener("pointerdown", onPointer, true);
  }, [active]);
}

export function Menu({
  open,
  anchor,
  items,
  label,
  side = "bottom-start",
  openedWithKeyboard,
  onClose,
  within,
}: {
  open: boolean;
  anchor: RefObject<HTMLElement | null>;
  items: MenuEntry[];
  label: string;
  side?: Side;
  openedWithKeyboard?: boolean;
  onClose: (how: MenuClose) => void;
  /** Fit the menu inside this element, 8 px from each side, instead of beside the trigger. */
  within?: RefObject<HTMLElement | null>;
}) {
  const { mounted, leaving } = usePresence(open, 130);
  useOutside(open, () => [anchor.current], () => onClose("outside"));
  if (!mounted) {
    return null;
  }
  return (
    <MenuPopup
      anchorEl={anchor.current}
      side={side}
      items={items}
      label={label}
      focus={openedWithKeyboard ? "first" : "none"}
      leaving={leaving}
      within={within?.current}
      onClose={(how) => {
        onClose(how);
        if (how === "escape" || how === "select") {
          anchor.current?.focus();
        }
      }}
    />
  );
}

export interface MenuBarMenu {
  id: string;
  label: string;
  items: MenuEntry[];
  /** A top-level item that acts at once (Settings) instead of opening a menu; its `items` are empty. */
  run?: () => void;
}

/**
 * `menus` is called each time the bar draws, which includes opening a menu, so
 * checks and availability are read fresh then; nothing has to tell the bar
 * what changed.
 */
export function MenuBar({ menus: build, label }: { menus: () => MenuBarMenu[]; label: string }) {
  const menus = build();
  const [open, setOpen] = useState<{ index: number; focus: Focus } | null>(null);
  const [roving, setRoving] = useState(0);
  const triggers = useRef<(HTMLButtonElement | null)[]>([]);
  const barRef = useRef<HTMLDivElement>(null);
  const lastOpen = useRef(0);
  const { mounted, leaving } = usePresence(open !== null, 130);
  if (open) {
    lastOpen.current = open.index;
  }

  useOutside(open !== null, () => [barRef.current], () => setOpen(null));

  const openAt = (index: number, focus: Focus) => {
    setRoving(index);
    setOpen({ index, focus });
  };
  const move = (delta: 1 | -1, keepOpen: boolean) => {
    const base = open?.index ?? roving;
    const next = (base + delta + menus.length) % menus.length;
    setRoving(next);
    if (keepOpen && !menus[next]!.run) {
      setOpen({ index: next, focus: "first" });
    } else {
      setOpen(null);
      triggers.current[next]?.focus();
    }
  };

  const activate = (index: number, focus: Focus) => {
    const run = menus[index]!.run;
    if (!run) {
      openAt(index, focus);
      return;
    }
    setRoving(index);
    setOpen(null);
    run();
  };

  const onTriggerKey = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        move(1, open !== null);
        return;
      case "ArrowLeft":
        event.preventDefault();
        move(-1, open !== null);
        return;
      case "ArrowDown":
      case "Enter":
      case " ":
        event.preventDefault();
        activate(index, "first");
        return;
      case "ArrowUp":
        event.preventDefault();
        activate(index, "last");
        return;
      case "Home":
        event.preventDefault();
        setRoving(0);
        triggers.current[0]?.focus();
        return;
      case "End":
        event.preventDefault();
        setRoving(menus.length - 1);
        triggers.current[menus.length - 1]?.focus();
        return;
      case "Escape":
        if (open) {
          event.preventDefault();
          setOpen(null);
        }
    }
  };

  const shownMenu = mounted ? menus[open?.index ?? lastOpen.current] : undefined;

  return (
    <div ref={barRef} className="menubar" role="menubar" aria-label={label}>
      {menus.map((m, i) => (
        <button
          key={m.id}
          ref={(el) => {
            triggers.current[i] = el;
          }}
          type="button"
          role="menuitem"
          className="menubar-trigger"
          aria-haspopup={m.run ? undefined : "menu"}
          aria-expanded={m.run ? undefined : open?.index === i}
          tabIndex={i === roving ? 0 : -1}
          onClick={(e) => (open?.index === i ? setOpen(null) : activate(i, e.detail === 0 ? "first" : "none"))}
          onPointerEnter={() => {
            if (open && open.index !== i && !m.run) {
              openAt(i, "none");
              triggers.current[i]?.focus({ preventScroll: true });
            }
          }}
          onKeyDown={(e) => onTriggerKey(e, i)}
        >
          {m.label}
        </button>
      ))}
      {shownMenu && (
        <MenuPopup
          key={shownMenu.id}
          anchorEl={triggers.current[open?.index ?? lastOpen.current] ?? null}
          side="bottom-start"
          items={shownMenu.items}
          label={shownMenu.label}
          focus={open?.focus ?? "none"}
          leaving={leaving}
          onSideways={(d) => move(d, true)}
          onClose={(how) => {
            const trigger = triggers.current[open?.index ?? roving];
            setOpen(null);
            if (how === "escape" || how === "select") {
              trigger?.focus();
            }
          }}
        />
      )}
    </div>
  );
}
