// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { cloud } from "../cloud";
import type { ProjectPlace, StudioBrand } from "../cloud/types";
import { inTauri } from "../lib/bridge";
import { loadBrandKit, useBroll } from "../panels/broll/actions";
import { useApp } from "../state/store";
import { errorText } from "../state/tasks";
import { Button } from "../ui/Button";

const NO_CLIENT = "";
const NEW_CLIENT = "new";
/** The logo's height on the review page is 28 px; four times that stays sharp on any screen. */
const LOGO_HEIGHT = 112;
const LOGO_MAX_WIDTH = 4 * LOGO_HEIGHT;

export function ClientPicker({
  project,
  place,
  onPlace,
  announce,
}: {
  project: string;
  place: ProjectPlace;
  onPlace: (place: ProjectPlace) => void;
  announce: (text: string) => void;
}) {
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const select = useRef<HTMLSelectElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const clients = place.clients ?? [];

  useEffect(() => {
    if (naming) field.current?.focus();
  }, [naming]);

  const move = async (client: string | null) => {
    setProblem(null);
    setBusy(true);
    try {
      const now = await cloud().setPlace(project, client);
      onPlace(now);
      announce(now.client ? `Moved to ${now.client.name}` : "Moved to no client");
    } catch (e) {
      setProblem(`Couldn't move the video. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  };

  const stopNaming = () => {
    setNaming(false);
    setName("");
    setProblem(null);
    // Back to the picker, which never showed "New client…" as chosen.
    requestAnimationFrame(() => select.current?.focus());
  };

  const create = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!name.trim()) {
      setProblem("Name the client, such as their company.");
      field.current?.focus();
      return;
    }
    setProblem(null);
    setBusy(true);
    try {
      const made = await cloud().createClient(name.trim());
      onPlace(await cloud().setPlace(project, made.id));
      announce(`Made ${made.name} and moved the video there`);
      setNaming(false);
      setName("");
      requestAnimationFrame(() => select.current?.focus());
    } catch (e) {
      setProblem(errorText(e));
      field.current?.focus();
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="share-section" aria-labelledby="share-client-h">
      <h3 id="share-client-h" className="share-h3">
        <label htmlFor="share-client">Client</label>
      </h3>
      {naming ? (
        <form className="share-client-new" onSubmit={(e) => void create(e)} noValidate>
          <input
            ref={field}
            id="share-client"
            className="field-input"
            name="client-name"
            autoComplete="organization"
            maxLength={80}
            placeholder="Acme Inc."
            aria-invalid={problem ? true : undefined}
            aria-describedby={problem ? "share-client-error" : undefined}
            value={name}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => {
              // Escape leaves naming, not the dialog.
              if (e.key === "Escape") {
                e.stopPropagation();
                stopNaming();
              }
            }}
          />
          <Button variant="primary" type="submit" aria-disabled={busy ? true : undefined} data-tip={busy ? "Making the client…" : undefined}>
            Make client
          </Button>
          <Button variant="ghost" type="button" onClick={stopNaming}>
            Cancel
          </Button>
        </form>
      ) : (
        <select
          ref={select}
          id="share-client"
          className="field-select share-client"
          value={place.client?.id ?? NO_CLIENT}
          disabled={busy}
          aria-describedby={problem ? "share-client-error" : place.client ? "share-client-hint" : undefined}
          onChange={(e) => {
            const value = e.target.value;
            if (value === NEW_CLIENT) setNaming(true);
            else void move(value === NO_CLIENT ? null : value);
          }}
        >
          <option value={NO_CLIENT}>No client</option>
          {clients.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name}
            </option>
          ))}
          {place.manage && <option value={NEW_CLIENT}>New client…</option>}
        </select>
      )}
      {problem ? (
        <p id="share-client-error" className="field-error">
          {problem}
        </p>
      ) : (
        place.client &&
        !naming && (
          <p id="share-client-hint" className="field-hint">
            Only {place.client.name}’s people and your studio see this video.
          </p>
        )
      )}
    </section>
  );
}

function hex6(color: string | undefined): string | null {
  if (!color) return null;
  const c = color.trim().toLowerCase();
  if (/^#[0-9a-f]{6}$/.test(c)) return c;
  if (/^#[0-9a-f]{3}$/.test(c)) return `#${Array.from(c.slice(1)).map((d) => d + d).join("")}`;
  return null;
}

/**
 * The brand kit's logo as a small PNG (base64), or null when the kit has no
 * logo or this isn't the desktop app. Drawn through an <img>, so an SVG's
 * scripts never run, and only the picture's pixels are sent.
 */
async function logoPng(): Promise<string | null> {
  if (!inTauri) return null;
  const bytes = new Uint8Array(await invoke<ArrayBuffer>("brand_logo"));
  if (bytes.byteLength === 0) return null;
  const svg = bytes[0] !== 0x89;
  const url = URL.createObjectURL(new Blob([bytes], { type: svg ? "image/svg+xml" : "image/png" }));
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    // An SVG without a size draws at the browser's default box.
    const w = img.naturalWidth || 300;
    const h = img.naturalHeight || 150;
    const scale = Math.min(1, LOGO_HEIGHT / h, LOGO_MAX_WIDTH / w);
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(w * scale));
    canvas.height = Math.max(1, Math.round(h * scale));
    canvas.getContext("2d")?.drawImage(img, 0, 0, canvas.width, canvas.height);
    const png = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
    if (!png) throw new Error("Couldn't draw the brand kit's logo. Choose a PNG in Brand kit.");
    const data = new Uint8Array(await png.arrayBuffer());
    let text = "";
    for (const b of data) text += String.fromCharCode(b);
    return btoa(text);
  } catch (e) {
    throw e instanceof Error && e.message.startsWith("Couldn't") ? e : new Error("Couldn't read the brand kit's logo. Choose it again in Brand kit.");
  } finally {
    URL.revokeObjectURL(url);
  }
}

type Loaded = { state: "loading" } | { state: "failed"; why: string } | { state: "ready"; brand: StudioBrand | null };

export function ReviewPageBrand({ fallbackName, announce, onClose }: { fallbackName: string; announce: (text: string) => void; onClose: () => void }) {
  const kit = useBroll((s) => s.brandKit);
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);

  const load = () => {
    setLoaded({ state: "loading" });
    cloud()
      .brand()
      .then((brand) => {
        setLoaded({ state: "ready", brand });
        setName(brand?.name ?? fallbackName);
      })
      .catch((e: unknown) => setLoaded({ state: "failed", why: errorText(e) }));
  };
  useEffect(() => {
    load();
    if (!useBroll.getState().brandKit) void loadBrandKit();
    // Once per opening; `load` only closes over setters.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- load is remade every render (it reads fallbackName); the brand is read once per opening
  }, []);

  const color = hex6(kit?.colors[0]);
  const hasLogo = Boolean(kit?.logo);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    if (!name.trim()) {
      setProblem("Give the name clients know your studio by.");
      field.current?.focus();
      return;
    }
    setProblem(null);
    setSaving(true);
    try {
      const logo = hasLogo ? await logoPng() : null;
      // Outside the desktop app the logo can't be read, so the one kept stays.
      const brand = await cloud().setBrand({ name: name.trim(), color }, logo === null && hasLogo ? undefined : logo ? { type: "image/png", data: logo } : null);
      setLoaded({ state: "ready", brand });
      announce("Saved the review page");
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  const brandKit = () => {
    onClose();
    useApp.getState().openDialog("brandKit");
  };

  return (
    <section className="share-section" aria-labelledby="share-brand-h">
      <h3 id="share-brand-h" className="share-h3">
        Review page
      </h3>
      {loaded.state === "failed" ? (
        <div className="share-failed">
          <p>Couldn't load the review page. {loaded.why}</p>
          <Button onClick={load}>Try again</Button>
        </div>
      ) : (
        <form className="share-brand" onSubmit={(e) => void save(e)} noValidate>
          <label className="sr-only" htmlFor="share-brand-name">
            Studio name
          </label>
          <input
            ref={field}
            id="share-brand-name"
            className="field-input"
            name="studio-name"
            autoComplete="organization"
            maxLength={80}
            placeholder="North & Co"
            disabled={loaded.state === "loading"}
            aria-invalid={problem ? true : undefined}
            aria-describedby={problem ? "share-brand-error" : "share-brand-hint"}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <Button type="submit" aria-disabled={saving || loaded.state === "loading" ? true : undefined} data-tip={saving ? "Saving…" : undefined}>
            Save
          </Button>
        </form>
      )}
      {problem && (
        <p id="share-brand-error" className="field-error">
          {problem}
        </p>
      )}
      {loaded.state !== "failed" && (
        <p id="share-brand-hint" className="field-hint">
          {hasLogo || color ? "Review links show this name with your brand kit’s logo and colour." : "Review links show this name. "}
          {!hasLogo && !color && (
            <button type="button" className="linkbtn" onClick={brandKit}>
              Add your logo in Brand kit
            </button>
          )}
        </p>
      )}
    </section>
  );
}
