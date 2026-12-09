// SPDX-License-Identifier: AGPL-3.0-only
// Each element plays through its own gain into one master gain, then a
// limiter, so the preview plays at the export's loudness: a clip turned up
// plays louder than its file, which an element's volume (at most 1) can't.
// Without Web Audio (tests) volumes fall back to the elements' own, capped at 1.

const fromDb = (db: number) => Math.pow(10, db / 20);

/** The master gain's range, dB: past this, something measured wrong. */
const MASTER_LIMIT = 24;

export class Mixer {
  private ctx: AudioContext | null = null;
  private master: GainNode | null = null;
  private masterDb = 0;
  private gains = new WeakMap<HTMLMediaElement, GainNode>();

  private graph(): { ctx: AudioContext; master: GainNode } | null {
    if (this.ctx && this.master) return { ctx: this.ctx, master: this.master };
    if (typeof AudioContext === "undefined") return null;
    const ctx = new AudioContext();
    const master = ctx.createGain();
    master.gain.value = fromDb(this.masterDb);
    const limiter = ctx.createDynamicsCompressor();
    limiter.threshold.value = -1.5;
    limiter.knee.value = 0;
    limiter.ratio.value = 20;
    limiter.attack.value = 0.002;
    limiter.release.value = 0.1;
    master.connect(limiter).connect(ctx.destination);
    this.ctx = ctx;
    this.master = master;
    return { ctx, master };
  }

  private node(el: HTMLMediaElement): GainNode | null {
    const known = this.gains.get(el);
    if (known) return known;
    const g = this.graph();
    if (!g) return null;
    const gain = g.ctx.createGain();
    try {
      g.ctx.createMediaElementSource(el).connect(gain).connect(g.master);
    } catch {
      // Already routed elsewhere: it keeps its own volume.
      return null;
    }
    el.volume = 1;
    this.gains.set(el, gain);
    return gain;
  }

  /** Linear gain, 1 as recorded. */
  volume(el: HTMLMediaElement, gain: number): void {
    const node = this.node(el);
    if (!node) {
      const capped = Math.min(1, gain);
      if (Math.abs(el.volume - capped) > 1e-3) el.volume = capped;
      return;
    }
    if (Math.abs(node.gain.value - gain) > 1e-4) node.gain.value = gain;
  }

  /** dB, what the export's leveller adds. */
  setMaster(db: number): void {
    this.masterDb = Math.max(-MASTER_LIMIT, Math.min(MASTER_LIMIT, db));
    if (this.master) this.master.gain.value = fromDb(this.masterDb);
  }

  /** Browsers start sound held until someone presses something. */
  resume(): void {
    if (this.ctx?.state === "suspended") void this.ctx.resume().catch(() => undefined);
  }
}

/** One for the app: an element can be routed into Web Audio only once, and React may mount the player twice on the same elements. */
export const mixer = new Mixer();
