// SPDX-License-Identifier: AGPL-3.0-only
// Dev only (?ui=new&parts), left out of production builds.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { useApp } from "../state/store";
import { applyThemeChoice } from "../state/theme";
import { Avatar, EmptyState, LockedCard, PanelHeader, Spinner } from "../ui/bits";
import { Button, Kbd, Tool } from "../ui/Button";
import { ChoiceChips, Field, Segmented, SelectField, Slider, SwitchRow } from "../ui/controls";
import { Dialog, DialogStep } from "../ui/Dialog";
import { Menu, MenuBar, type MenuEntry } from "../ui/Menu";
import { Popover } from "../ui/Popover";
import { Splitter } from "../ui/Splitter";
import { TooltipLayer } from "../ui/Tooltip";
import { toast, ToastRegion } from "../ui/Toast";
import "./parts.css";

function Part({ title, children, note }: { title: string; children: ReactNode; note?: string }) {
  return (
    <section className="parts-card" aria-label={title}>
      <h2 className="parts-title">{title}</h2>
      {note && <p className="parts-note">{note}</p>}
      <div className="parts-body">{children}</div>
    </section>
  );
}

function PopoverDemo() {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  return (
    <>
      <Button ref={ref} variant="ghost" icon="robot" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        Agents
      </Button>
      <Popover open={open} onClose={() => setOpen(false)} anchor={ref} side="bottom-start" labelledBy="demo-pop" width={320}>
        <div className="popover-head">
          <h2 id="demo-pop">A popover</h2>
          <p>Scales in from its trigger over 200 ms. Escape closes it and returns focus to the button.</p>
        </div>
        <div style={{ display: "flex", gap: 8, padding: "4px 10px 10px" }}>
          <Button onClick={() => setOpen(false)}>Close</Button>
          <Button variant="primary" onClick={() => setOpen(false)}>
            Add agent
          </Button>
        </div>
      </Popover>
    </>
  );
}

function MenuDemo() {
  const [open, setOpen] = useState<null | "pointer" | "keyboard">(null);
  const [mode, setMode] = useState("review");
  const [snap, setSnap] = useState(true);
  const ref = useRef<HTMLButtonElement>(null);
  const items: MenuEntry[] = [
    { kind: "group", label: "Agents on this video" },
    { kind: "radio", id: "a", label: "Claude", checked: mode === "review", onSelect: () => setMode("review") },
    { kind: "radio", id: "b", label: "Claude, B-roll", checked: mode === "broll", onSelect: () => setMode("broll") },
    { kind: "separator" },
    { kind: "check", id: "snap", label: "Snap", keys: "N", checked: snap, onSelect: () => setSnap((v) => !v) },
    { kind: "item", id: "new", label: "New agent…", keys: "Mod+Shift+N", onSelect: () => toast({ text: "New agent opens in phase 2c." }) },
    { kind: "item", id: "manage", label: "Manage agents", disabled: "Arrives in phase 6", onSelect: () => {} },
    {
      kind: "submenu",
      id: "more",
      label: "Open recent",
      items: [
        { kind: "item", id: "r1", label: "founder-update", onSelect: () => toast({ text: "Opened founder-update" }) },
        { kind: "item", id: "r2", label: "q3-teaser", onSelect: () => toast({ text: "Opened q3-teaser" }) },
      ],
    },
  ];
  return (
    <>
      <Button
        ref={ref}
        aria-haspopup="menu"
        aria-expanded={open !== null}
        onClick={(e) => setOpen((v) => (v ? null : e.detail === 0 ? "keyboard" : "pointer"))}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            setOpen("keyboard");
          }
        }}
      >
        Open a menu
      </Button>
      <Menu open={open !== null} anchor={ref} items={items} label="Agent menu" openedWithKeyboard={open === "keyboard"} onClose={() => setOpen(null)} />
    </>
  );
}

function DialogDemo() {
  const [open, setOpen] = useState(false);
  const [step, setStep] = useState(1);
  const [dir, setDir] = useState<"fwd" | "back">("fwd");
  const [kind, setKind] = useState("everything");
  const go = (n: number) => {
    setDir(n > step ? "fwd" : "back");
    setStep(n);
  };
  return (
    <>
      <Button
        onClick={() => {
          setStep(1);
          setOpen(true);
        }}
      >
        Open a dialog
      </Button>
      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        title={step === 1 ? "New agent" : "Connect Claude"}
        description={step === 1 ? "Choose where it runs. You can add more agents later." : "Saved in your system keychain. Never written to the project."}
        footer={
          <>
            <span className="dialog-foot-note">{step === 1 ? "Step 1 of 2" : "Add the key to continue"}</span>
            {step === 2 && <Button onClick={() => go(1)}>Back</Button>}
            <Button variant="primary" onClick={() => (step === 1 ? go(2) : setOpen(false))}>
              {step === 1 ? "Continue" : "Add agent"}
            </Button>
          </>
        }
      >
        <DialogStep step={String(step)} direction={dir}>
          {step === 1 ? (
            <ChoiceChips
              label="What it works on"
              value={kind}
              onChange={setKind}
              options={[
                { value: "everything", label: "Everything" },
                { value: "cuts", label: "Cuts and takes" },
                { value: "captions", label: "Captions" },
                { value: "broll", label: "B-roll" },
                { value: "audio", label: "Audio" },
                { value: "color", label: "Color" },
              ]}
              hint="It only proposes changes in its own area."
            />
          ) : (
            <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <Field label="Name" placeholder="Claude, B-roll" />
              <Field label="Anthropic key" type="password" placeholder="sk-ant-…" autoComplete="off" hint="Saved in your system keychain. Never written to the project." />
            </div>
          )}
        </DialogStep>
      </Dialog>
    </>
  );
}

function SplitterDemo() {
  const [width, setWidth] = useState(180);
  const boxRef = useRef<HTMLDivElement>(null);
  return (
    <div style={{ display: "flex", height: 80, borderRadius: 10, background: "rgba(var(--fg), .03)", overflow: "hidden" }}>
      <div ref={boxRef} style={{ position: "relative", width, flex: "none", boxShadow: "inset -1px 0 0 var(--color-hairline)", padding: 12, fontSize: 12 }}>
        <Splitter
          label="Resize the demo panel"
          orientation="vertical"
          edge="right"
          value={width}
          min={120}
          max={320}
          defaultValue={180}
          onLive={(v) => {
            if (boxRef.current) boxRef.current.style.width = `${v}px`;
          }}
          onCommit={setWidth}
        />
        <span className="mono" style={{ color: "var(--color-text-tertiary)" }}>
          {width} px
        </span>
      </div>
      <div style={{ flex: 1, padding: 12, fontSize: 12, color: "var(--color-text-tertiary)" }}>Drag the edge, or focus it and use the arrows, Home, End; double-click resets.</div>
    </div>
  );
}

export function PartsPage() {
  const theme = useApp((s) => s.theme);
  const setView = useApp((s) => s.setView);
  const [seg, setSeg] = useState<"top" | "middle" | "bottom">("bottom");
  const [on, setOn] = useState(true);
  const [off, setOff] = useState(false);
  const [size, setSize] = useState(100);
  const [speed, setSpeed] = useState(100);
  const [chip, setChip] = useState("clean");
  const [codec, setCodec] = useState("h264");
  const [pressed, setPressed] = useState(true);
  useEffect(() => applyThemeChoice(theme), [theme]);

  return (
    <div className="parts scroll">
      <header className="parts-head">
        <div>
          <h1 className="parts-h1">Shared parts</h1>
          <p className="parts-note">Phase 1 of the redesign. Every part works by keyboard; motion follows your system's reduce-motion setting.</p>
        </div>
        <Segmented
          label="Theme"
          value={theme}
          onChange={(next) => setView({ theme: next })}
          options={[
            { value: "dark", label: "Dark" },
            { value: "light", label: "Light" },
            { value: "system", label: "System" },
          ]}
        />
      </header>
      <div className="parts-grid">
        <Part title="Buttons" note="28 px. Press scales to 0.96. A control that can't be used stays focusable and says why.">
          <div className="parts-row">
            <Button>Default</Button>
            <Button variant="primary">Approve</Button>
            <Button variant="ghost">Accept all</Button>
            <Button icon="export" keys="Mod+M">
              Export
            </Button>
            <Button disabled="Nothing is waiting">Accept all</Button>
          </div>
          <div className="parts-row">
            <Button size="large" variant="primary" icon="folder">
              Open a folder
            </Button>
            <Button size="large" icon="plus">
              New project
            </Button>
            <button type="button" className="linkbtn">
              Reset to transcript
            </button>
          </div>
        </Part>

        <Part title="Tools and tooltips" note="Tooltips wait 450 ms, then appear instantly while you move between tools. Arrow keys move along a toolbar.">
          <div className="parts-row toolbar">
            <Tool label="Undo" icon="undo" keys="Mod+Z" />
            <Tool label="Redo" icon="redo" keys="Mod+Shift+Z" disabled="Nothing to redo" />
            <span className="tool-sep" aria-hidden="true" />
            <Tool label="Select" icon="select" keys="V" pressed={pressed} onClick={() => setPressed(true)} />
            <Tool label="Cut" icon="cut" keys="C" pressed={!pressed} onClick={() => setPressed(false)} />
            <Tool label="Split at playhead" icon="split" keys="Mod+K" />
            <Tool label="Snap" icon="snap" keys="N" pressed />
            <Tool label="Add marker" icon="marker" keys="M" />
            <Tool label="Delete track" icon="trash" danger />
          </div>
          <div className="parts-row">
            <Kbd keys="Mod+K" />
            <Kbd keys="Shift+Delete" />
            <Kbd keys="Mod+Shift+S" />
          </div>
        </Part>

        <Part title="Segmented and chips">
          <Segmented
            label="Position"
            value={seg}
            onChange={setSeg}
            options={[
              { value: "top", label: "Top" },
              { value: "middle", label: "Middle" },
              { value: "bottom", label: "Bottom" },
            ]}
          />
          <ChoiceChips
            label="Style"
            value={chip}
            onChange={setChip}
            options={[
              { value: "clean", label: "Clean" },
              { value: "boxed", label: "Boxed" },
              { value: "highlight", label: "Highlight" },
              { value: "bold", label: "Bold" },
              { value: "minimal", label: "Minimal" },
            ]}
          />
        </Part>

        <Part title="Switch rows">
          <div className="parts-flush">
            <SwitchRow label="Show captions" sub="Burned into exports and saved as an SRT file" checked={on} onChange={setOn} />
            <SwitchRow label="Keep voice pitch" checked={off} onChange={setOff} />
            <SwitchRow label="Smooth slow motion" sub="Slower to export" checked={false} onChange={() => {}} disabled="Arrives in phase 3" />
          </div>
        </Part>

        <Part title="Sliders" note="Double-click a slider or its label to reset it.">
          <div className="parts-flush">
            <Slider label="Size" value={size} min={50} max={200} defaultValue={100} format={(v) => `${v}%`} onChange={setSize} />
            <Slider label="Speed" value={speed} min={10} max={400} step={5} defaultValue={100} format={(v) => `${(v / 100).toFixed(2)}×`} onChange={setSpeed} />
          </div>
        </Part>

        <Part title="Fields and selects">
          <Field label="File name" defaultValue="founder-update" hint="Saved in exports/ inside the project." />
          <Field label="Address" defaultValue="localhost:8080" error="llama.cpp isn't running at localhost:8080. Start llama-server, then try again." />
          <SelectField
            label="Video codec"
            value={codec}
            onChange={setCodec}
            options={[
              { value: "h264", label: "H.264" },
              { value: "h265", label: "H.265 (HEVC)" },
              { value: "prores", label: "ProRes 422 HQ" },
            ]}
          />
        </Part>

        <Part title="Menus" note="Menus open instantly and fade out in 130 ms. Arrows, Home, End, letters to jump, Right for a submenu.">
          <div className="parts-row">
            <MenuBar
              label="Demo menu bar"
              menus={() => [
                {
                  id: "file",
                  label: "File",
                  items: [
                    { kind: "item", id: "n", label: "New project…", keys: "Mod+N", onSelect: () => toast({ text: "New project" }) },
                    { kind: "item", id: "o", label: "Open project…", keys: "Mod+O", onSelect: () => toast({ text: "Open project" }) },
                    { kind: "separator" },
                    { kind: "item", id: "c", label: "Close project", keys: "Mod+W", disabled: "Open a project first", onSelect: () => {} },
                  ],
                },
                {
                  id: "edit",
                  label: "Edit",
                  items: [
                    { kind: "item", id: "u", label: "Undo", keys: "Mod+Z", onSelect: () => toast({ text: "Undo" }) },
                    { kind: "item", id: "r", label: "Redo", keys: "Mod+Shift+Z", onSelect: () => toast({ text: "Redo" }) },
                  ],
                },
                {
                  id: "view",
                  label: "View",
                  items: [{ kind: "check", id: "j", label: "Show agent column", keys: "Mod+J", checked: true, onSelect: () => {} }],
                },
              ]}
            />
            <MenuDemo />
          </div>
        </Part>

        <Part title="Popover and dialog" note="Popovers 200 ms from 0.97 at the trigger; dialogs 220 ms from 0.98. Steps slide 14 px with a 2 px blur.">
          <div className="parts-row">
            <PopoverDemo />
            <DialogDemo />
          </div>
        </Part>

        <Part title="Toasts" note="Plain ones leave after five seconds; ones with Undo, and errors, stay until dismissed.">
          <div className="parts-row">
            <Button onClick={() => toast({ text: "Exported 2 files to exports/" })}>Plain</Button>
            <Button onClick={() => toast({ text: "Deleted V3 track", action: { label: "Undo", run: () => toast({ text: "Brought back V3" }) } })}>
              With Undo
            </Button>
            <Button onClick={() => toast({ text: "Unable to read take-2.mp4. Check that the file is still there, then try again.", sticky: true })}>
              Error
            </Button>
          </div>
        </Part>

        <Part title="Splitter">
          <SplitterDemo />
        </Part>

        <Part title="Panel header, empty state, people">
          <div className="parts-flush" style={{ borderRadius: 10, background: "var(--color-bg)" }}>
            <PanelHeader title="Changes" sub="3 waiting, 1 in progress" action={<Button variant="ghost">Accept all</Button>} />
            <EmptyState title="Nothing to review" text="Changes the agent proposes wait here for you. Ask it for something in the agent column." />
          </div>
          <div className="parts-row">
            <Avatar name="Priya Shah" hue={20} />
            <Avatar name="Marco" hue={160} />
            <Avatar name="Claude" agent />
            <Avatar name="Priya Shah" hue={20} size="lg" />
            <Avatar name="Claude" agent size="lg" />
            <Spinner />
          </div>
        </Part>

        <Part title="Locked (Free plan)">
          <LockedCard
            title="Review with your team and clients"
            text="Invite people to comment on the video, pin notes to words and approve a version."
            plan="Comes with Creator and Team."
            onSeePlans={() => toast({ text: "Plans open in the browser." })}
          />
        </Part>
      </div>
      <TooltipLayer />
      <ToastRegion />
    </div>
  );
}
