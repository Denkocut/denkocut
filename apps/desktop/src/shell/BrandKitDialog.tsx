// SPDX-License-Identifier: AGPL-3.0-only
// Saving also restyles this video's graphics with it.

import { useEffect, useRef, useState, type FormEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { canUse, cloud, plansLine, seePlans, useCloudSession } from "../cloud";
import type { SharedKit, SharedKits } from "../cloud/types";
import { inTauri } from "../lib/bridge";
import { Spinner } from "../ui/bits";
import { LockedCard } from "../ui/LockedCard";
import { Button, Tool } from "../ui/Button";
import { shareKit, applySharedKit } from "./sharedKits";
import { errorText } from "../state/tasks";
import { useApp } from "../state/store";
import { Field, SelectField } from "../ui/controls";
import { Dialog } from "../ui/Dialog";
import { loadBrandKit, pickStyle, saveBrandKit, useBroll } from "../panels/broll/actions";
import { parseColors } from "../panels/broll/model";
import "../styles/broll.css";

const CAPTION_STYLES = [
  { value: "", label: "Keep each project's" },
  { value: "outline", label: "Outline" },
  { value: "shadow", label: "Shadow" },
  { value: "boxed", label: "Boxed" },
  { value: "highlight", label: "Highlight" },
  { value: "keywords", label: "Key words" },
] as const;
type CaptionChoice = (typeof CAPTION_STYLES)[number]["value"];

export function BrandKitDialog({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  const kit = useBroll((s) => s.brandKit);
  const missing = useBroll((s) => s.brandMissing);
  const hasProject = useApp((s) => !!s.project);
  const [logo, setLogo] = useState("");
  const [font, setFont] = useState("");
  const [colors, setColors] = useState("");
  const [caption, setCaption] = useState<CaptionChoice>("");
  const [colorError, setColorError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const colorsRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (isOpen) void loadBrandKit();
  }, [isOpen]);

  // Fill the form from the saved kit each time the dialog opens (and once it's read).
  useEffect(() => {
    if (!isOpen) return;
    setLogo(kit?.logo ?? "");
    setFont(kit?.font ?? "");
    setColors(kit?.colors.join(", ") ?? "");
    setCaption(CAPTION_STYLES.find((c) => c.value === kit?.caption_style)?.value ?? "");
    setColorError(null);
    setError(null);
  }, [isOpen, kit]);

  const choose = async (what: "logo" | "font") => {
    const picked = await open({
      title: what === "logo" ? "Choose your logo" : "Choose your font file",
      filters: what === "logo" ? [{ name: "Logo", extensions: ["png", "svg"] }] : [{ name: "Fonts", extensions: ["ttf", "otf", "woff", "woff2"] }],
    });
    if (typeof picked === "string") (what === "logo" ? setLogo : setFont)(picked);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const parsed = parseColors(colors);
    if ("error" in parsed) {
      setColorError(parsed.error);
      colorsRef.current?.focus();
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await saveBrandKit({
        ...(logo.trim() ? { logo: logo.trim() } : {}),
        ...(font.trim() ? { font: font.trim() } : {}),
        ...(parsed.colors.length ? { colors: parsed.colors.join(",") } : {}),
        ...(caption ? { caption_style: caption } : {}),
      });
      onClose();
      if (hasProject) void pickStyle("brand");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={isOpen}
      onClose={onClose}
      title="Your brand kit"
      description="Saved on this computer and used by every project."
      footer={
        <>
          {hasProject && <span className="dialog-foot-note">Saving also restyles this video's graphics with it.</span>}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="brand-kit-form" disabled={missing ? "Needs a newer engine." : saving ? "Saving…" : false}>
            {hasProject ? "Save and use it" : "Save"}
          </Button>
        </>
      }
    >
      <form id="brand-kit-form" className="bk-form" onSubmit={(e) => void submit(e)} noValidate>
        {missing && <p className="field-error">This engine can't save a brand kit yet. Update DenkoCut, then try again.</p>}
        {error && (
          <p className="field-error" role="alert">
            {error}
          </p>
        )}
        <Field
          label="Logo"
          hint="A PNG or SVG file. A transparent background works best."
          placeholder="C:\Brand\logo.png"
          value={logo}
          onChange={(e) => setLogo(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          trailing={inTauri ? <Button onClick={() => void choose("logo")}>Choose…</Button> : undefined}
        />
        <Field
          label="Font"
          hint="A font file, or the name of a font installed on this computer."
          placeholder="Inter"
          value={font}
          onChange={(e) => setFont(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          trailing={inTauri ? <Button onClick={() => void choose("font")}>Choose…</Button> : undefined}
        />
        <Field
          ref={colorsRef}
          label="Colours"
          hint="Up to three hex codes: accent, then text, then background."
          placeholder="#D9A441, #F4F1EA, #141416"
          value={colors}
          onChange={(e) => {
            setColors(e.target.value);
            setColorError(null);
          }}
          error={colorError}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
        />
        <SelectField<CaptionChoice> label="Caption style" options={CAPTION_STYLES} value={caption} onChange={setCaption} />
      </form>
      <SharedKitsSection open={isOpen} onClose={onClose} />
    </Dialog>
  );
}

const DAY = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });

type Loaded = { status: "loading" } | { status: "failed"; message: string } | { status: "ok"; shared: SharedKits };

function SharedKitsSection({ open: isOpen, onClose }: { open: boolean; onClose: () => void }) {
  const session = useCloudSession();
  const allowed = canUse(session, "sharedKits");
  const [loaded, setLoaded] = useState<Loaded>({ status: "loading" });
  const [busy, setBusy] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [said, setSaid] = useState("");

  const load = () => {
    setLoaded({ status: "loading" });
    cloud()
      .kits()
      .then((shared) => setLoaded({ status: "ok", shared }))
      .catch((e: unknown) => setLoaded({ status: "failed", message: errorText(e) }));
  };
  useEffect(() => {
    if (!isOpen || !allowed) return;
    setProblem(null);
    setSaid("");
    load();
  }, [isOpen, allowed]);

  if (!session.available || !session.signedIn) return null;
  if (!allowed) {
    return (
      <LockedCard
        title="Share your brand kit"
        text="Keep it in DenkoCut cloud for your other computers and your team, with its logo and font."
        plan={plansLine("sharedKits")}
        onSeePlans={() => {
          onClose();
          void seePlans();
        }}
      />
    );
  }

  const act = async (id: string, work: () => Promise<string>) => {
    if (busy) return;
    setBusy(id);
    setProblem(null);
    try {
      setSaid(await work());
      load();
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setBusy(null);
    }
  };
  const use = (kit: SharedKit) =>
    act(kit.id, async () => {
      await applySharedKit(kit);
      return `${kit.name} is now the brand kit on this computer.`;
    });
  const update = (kit: SharedKit) =>
    act(kit.id, async () => {
      await shareKit(kit.name, kit.id);
      return `${kit.name} now matches the kit on this computer.`;
    });
  const remove = (kit: SharedKit) =>
    act(kit.id, async () => {
      await cloud().deleteKit(kit.id);
      return `${kit.name} is no longer shared.`;
    });
  const share = (event: FormEvent) => {
    event.preventDefault();
    const named = name.trim();
    if (!named) {
      setProblem("Name the kit, so people can tell it apart.");
      return;
    }
    void act("new", async () => {
      await shareKit(named, null);
      setName("");
      return `${named} is shared.`;
    });
  };

  const shared = loaded.status === "ok" ? loaded.shared : null;
  const full = shared !== null && shared.limit !== null && shared.kits.length >= shared.limit;
  return (
    <section className="settings-section bk-shared" aria-labelledby="bk-shared-h">
      <h3 id="bk-shared-h">Shared kits</h3>
      {loaded.status === "loading" ? (
        <p className="ts-loading" role="status">
          <Spinner small /> Reading shared kits…
        </p>
      ) : loaded.status === "failed" ? (
        <div className="ts-problem" role="alert">
          <span>{loaded.message}</span>
          <Button onClick={load}>Try again</Button>
        </div>
      ) : (
        <>
          {loaded.shared.kits.length === 0 ? (
            <p className="bk-shared-note">No kits shared yet.</p>
          ) : (
            <>
              <ul className="bk-kits">
                {loaded.shared.kits.map((kit) => (
                  <li key={kit.id} className="bk-kit">
                    <span className="bk-swatches" aria-hidden="true">
                      {kit.colors.slice(0, 3).map((c) => (
                        <span key={c} style={{ background: c }} />
                      ))}
                    </span>
                    <span className="bk-kit-text">
                      <span className="bk-kit-name">{kit.name}</span>
                      <span className="bk-kit-meta">{`Updated by ${kit.by} on ${DAY.format(new Date(kit.updated))}`}</span>
                    </span>
                    <Button onClick={() => void use(kit)} disabled={busy === kit.id ? "Working…" : busy !== null} aria-label={`Use ${kit.name} on this computer`}>
                      Use
                    </Button>
                    {loaded.shared.canEdit && (
                      <>
                        <Button
                          variant="ghost"
                          onClick={() => void update(kit)}
                          disabled={busy !== null}
                          aria-label={`Update ${kit.name} with the kit on this computer`}
                          data-tip="Replace it with the kit on this computer"
                        >
                          Update
                        </Button>
                        <Tool icon="close" label={`Stop sharing ${kit.name}`} disabled={busy !== null} onClick={() => void remove(kit)} />
                      </>
                    )}
                  </li>
                ))}
              </ul>
              <p className="bk-shared-note">Using one replaces the brand kit on this computer.</p>
            </>
          )}
          {loaded.shared.canEdit &&
            (full ? (
              <p className="bk-shared-note">
                {loaded.shared.limit === 1 ? "Your plan shares one kit. Update it to share this computer's." : `Your plan shares up to ${loaded.shared.limit} kits. Update one to share this computer's.`}
              </p>
            ) : (
              <form className="bk-share" onSubmit={share} noValidate>
                <Field label="Share this computer's kit as" placeholder="Northwind" value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
                <Button type="submit" disabled={busy === "new" ? "Sharing…" : busy !== null}>
                  Share
                </Button>
              </form>
            ))}
        </>
      )}
      {problem && (
        <p className="field-error" role="alert">
          {problem}
        </p>
      )}
      <span className="sr-only" role="status">
        {said}
      </span>
    </section>
  );
}
