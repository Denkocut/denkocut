// SPDX-License-Identifier: AGPL-3.0-only
// Paying happens on the payment provider's own page in the browser; the cloud
// changes the account when the payment arrives, so this page reads everything
// again whenever the window comes back into focus.

import { useEffect, useId, useState } from "react";
import { cloud, refreshSession, useCloudSession } from "../cloud";
import {
  aiHighlight,
  cellFor,
  groupOf,
  PLAN_CARD,
  PLAN_FEATURES,
  PLAN_FOR,
  PLAN_GROUPS,
  recommended,
  type Cell,
  type PlanGroupId,
} from "../cloud/planFeatures";
import type { AiAccount, Billing, CheckoutItem, Period, Plan, PlanPrice, Spent, SyncedProjects } from "../cloud/types";
import { storageLine } from "../engine/syncModel";
import { credits } from "../lib/format";
import { useApp } from "../state/store";
import { errorText } from "../state/tasks";
import { Spinner } from "../ui/bits";
import { Button, Tool } from "../ui/Button";
import { Segmented, SelectField } from "../ui/controls";
import { Dialog } from "../ui/Dialog";
import { Icon } from "../ui/Icon";
import "../styles/cloud.css";

const COUNT = new Intl.NumberFormat("en-US");
const seatCount = (n: number) => (new Intl.PluralRules("en-US").select(n) === "one" ? `${n} seat` : `${n} seats`);
const day = (iso: string) => new Date(iso).toLocaleDateString(undefined, { month: "long", day: "numeric", timeZone: "UTC" });

/** Daily limits offered on paid plans, in credits. */
const DAILY_LIMITS = [500, 1000, 2000, 5000, 10000, 25000];
/** The most seats bought here; the cloud refuses more. */
const MAX_SEATS = 1000;

type Loaded = { status: "loading" } | { status: "failed"; message: string } | { status: "ok"; billing: Billing; ai: AiAccount | null; storage: SyncedProjects["storage"] | null };
type Said = { tone: "note" | "problem"; text: string };

function planLine(billing: Billing): string | null {
  const sub = billing.subscription;
  if (!sub) return null;
  if (sub.status === "past_due") return "The last payment didn't go through. Update your card in Manage billing to keep this plan.";
  if (!sub.renews) return null;
  return sub.cancelAtPeriodEnd ? `Ends on ${day(sub.renews)}.` : `Renews on ${day(sub.renews)}.`;
}

export function BillingDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const session = useCloudSession();
  const [loaded, setLoaded] = useState<Loaded>({ status: "loading" });
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<Said | null>(null);

  const load = async (quiet = false) => {
    if (!quiet) setLoaded({ status: "loading" });
    try {
      const [billing, ai, synced] = await Promise.all([
        cloud().billing(),
        cloud().ai().catch(() => null),
        // Storage comes with sync (Creator and up); on Free there's none to show.
        cloud()
          .syncedProjects()
          .catch(() => null),
      ]);
      setLoaded({ status: "ok", billing, ai, storage: synced?.storage ?? null });
    } catch (e) {
      setLoaded({ status: "failed", message: errorText(e) });
    }
  };

  useEffect(() => {
    if (!open) return;
    setSaid(null);
    setBusy(null);
    if (session.signedIn) void load();
  }, [open, session.signedIn]);

  // Back from paying in the browser: the plan or balance may have changed.
  // The session itself is read again on focus for the whole app (cloud/index.ts).
  useEffect(() => {
    if (!open || !session.signedIn) return;
    const back = () => void load(true);
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [open, session.signedIn]);

  const run = async (id: string, work: () => Promise<string | null>) => {
    if (busy) return;
    setBusy(id);
    setSaid(null);
    try {
      const note = await work();
      if (note) setSaid({ tone: "note", text: note });
    } catch (e) {
      setSaid({ tone: "problem", text: errorText(e) });
    } finally {
      setBusy(null);
    }
  };

  /** `done` is what to say when a plan changes at once, without paying in the browser. */
  const buy = (item: CheckoutItem, done: string) =>
    run("plan" in item ? `plan-${item.plan}-${item.period}` : `topup-${item.topup}`, async () => {
      const outcome = await cloud().checkout(item);
      if (outcome === "changed") {
        await refreshSession();
        await load(true);
        return done;
      }
      return "Finish paying in your browser. This updates when you come back.";
    });

  const changeSeats = (seats: number) =>
    run("seats", async () => {
      const billing = await cloud().setSeats(seats);
      setLoaded((l) => (l.status === "ok" ? { ...l, billing } : l));
      return `You have ${seatCount(seats)} now.`;
    });

  const manage = () =>
    run("manage", async () => {
      await cloud().manageBilling();
      return "Manage billing opened in your browser.";
    });

  const setLimit = (value: string) =>
    run("limit", async () => {
      const ai = await cloud().setDailyCap(value === "default" ? null : Number(value));
      setLoaded((l) => (l.status === "ok" ? { ...l, ai } : l));
      return null;
    });

  let body;
  if (!session.signedIn) {
    body = (
      <div className="share-failed">
        <span>Sign in to DenkoCut to see plans and billing.</span>
        <Button variant="primary" onClick={() => useApp.getState().openDialog("signIn")}>
          Sign in
        </Button>
      </div>
    );
  } else if (loaded.status === "loading") {
    body = (
      <p className="share-wait" role="status">
        <Spinner small /> Loading your plan…
      </p>
    );
  } else if (loaded.status === "failed") {
    body = (
      <div className="share-failed" role="alert">
        <span>{loaded.message}</span>
        <Button onClick={() => void load()}>Try again</Button>
      </div>
    );
  } else {
    const { billing, ai, storage } = loaded;
    const current = billing.plans.find((p) => p.plan === billing.plan);
    const currentPrice = current && (billing.subscription?.period === "yearly" && current.yearly ? current.yearly : current.monthly);
    const line = planLine(billing);
    body = (
      <>
        <div className="billing-summary">
          <section className="billing-tile" aria-labelledby="billing-plan">
            <h3 className="billing-label" id="billing-plan">
              Your plan
            </h3>
            <p className="billing-figure">{current?.name ?? (billing.plan === "free" ? "Free" : billing.plan)}</p>
            {currentPrice && (
              <p className="billing-sub">
                {currentPrice.price}
                {currentPrice.note && <span className="billing-sub-note">{currentPrice.note}</span>}
              </p>
            )}
            {line && <p className={billing.subscription?.status === "past_due" ? "billing-warn" : "billing-sub"}>{line}</p>}
            {storage && <p className="billing-sub">Cloud storage: {storageLine(storage)}</p>}
            {billing.subscription && current?.minSeats != null && (
              <SeatsRow
                seats={billing.subscription.seats}
                used={billing.subscription.seatsUsed}
                min={current.minSeats}
                planName={current.name}
                busy={busy}
                onSave={(n) => void changeSeats(n)}
              />
            )}
            {billing.portal && (
              <Button className="billing-tile-action" aria-busy={busy === "manage"} onClick={() => void manage()}>
                Manage billing
              </Button>
            )}
          </section>
          {ai && <AiTile ai={ai} billing={billing} busy={busy} onTopup={(n) => void buy({ topup: n }, "")} onLimit={(v) => void setLimit(v)} />}
        </div>

        <Plans billing={billing} busy={busy} onChoose={(item, done) => void buy(item, done)} />
      </>
    );
  }

  return (
    <Dialog open={open} onClose={onClose} title="Plans and billing" className="billing-page">
      <div className="billing-wrap">
        {/* What just happened: kept in place, empty, so a screen reader hears it when it changes. */}
        <p className={said?.tone === "problem" ? "billing-said billing-warn" : "billing-said"} role={said?.tone === "problem" ? "alert" : "status"}>
          {said?.text ?? ""}
        </p>
        {body}
      </div>
    </Dialog>
  );
}

function floorReason(min: number, used: number, planName: string): string {
  return used > min ? `${used} people are in your workspace` : `${planName} starts at ${seatCount(min)}`;
}

/** The number is a native spinbutton, so arrow keys step it. */
function SeatStepper({ value, min, floorWhy, onChange }: { value: number; min: number; floorWhy: string; onChange: (n: number) => void }) {
  const id = useId();
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const set = (n: number) => onChange(Math.min(MAX_SEATS, Math.max(min, n)));
  return (
    <div className="seat-stepper">
      <label className="seat-label" htmlFor={id}>
        Seats
      </label>
      <div className="seat-control">
        <Tool variant="ghost" icon="minus" label="Fewer seats" disabled={value <= min ? floorWhy : false} onClick={() => set(value - 1)} />
        <input
          id={id}
          className="seat-input"
          type="number"
          inputMode="numeric"
          min={min}
          max={MAX_SEATS}
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            const n = Number(e.target.value);
            if (Number.isInteger(n) && n >= min && n <= MAX_SEATS) onChange(n);
          }}
          onBlur={() => setText(String(value))}
        />
        <Tool variant="ghost" icon="plus" label="More seats" disabled={value >= MAX_SEATS} onClick={() => set(value + 1)} />
      </div>
    </div>
  );
}

function SeatsRow({
  seats,
  used,
  min,
  planName,
  busy,
  onSave,
}: {
  seats: number;
  used: number;
  min: number;
  planName: string;
  busy: string | null;
  onSave: (seats: number) => void;
}) {
  const [want, setWant] = useState(seats);
  useEffect(() => setWant(seats), [seats]);
  const floor = Math.max(min, used);
  return (
    <div className="billing-seats">
      <p className="billing-sub">
        {used} of {seatCount(seats)} taken
      </p>
      <div className="billing-seats-row">
        <SeatStepper value={want} min={floor} floorWhy={floorReason(min, used, planName)} onChange={setWant} />
        <Button aria-busy={busy === "seats"} disabled={want === seats || (busy !== null && busy !== "seats")} onClick={() => onSave(want)}>
          Change seats
        </Button>
      </div>
      <p className="billing-sub">Changing seats charges or credits the difference for the rest of this period.</p>
    </div>
  );
}

function AiTile({
  ai,
  billing,
  busy,
  onTopup,
  onLimit,
}: {
  ai: AiAccount;
  billing: Billing;
  busy: string | null;
  onTopup: (amount: number) => void;
  onLimit: (value: string) => void;
}) {
  const { balance, shared } = ai;
  // Free includes no credits: say where DenkoCut AI comes from, not a zero balance and a meter.
  if (billing.plan === "free" && balance.spendable === 0) {
    return (
      <section className="billing-tile" aria-labelledby="billing-ai">
        <h3 className="billing-label" id="billing-ai">
          DenkoCut AI
        </h3>
        <p className="billing-sub">Comes with the paid plans, with no keys to set up. On Free, use your own API key or a model on your computer.</p>
      </section>
    );
  }
  // Someone in a team workspace spends its balance; only its owner adds credits or sets the limit.
  const theirs = shared && !shared.manage ? shared.owner : null;
  const used = balance.dailyCap > 0 ? Math.min(1, balance.today / balance.dailyCap) : 0;
  const limitValue = balance.ownDailyCap == null ? "default" : String(balance.ownDailyCap);
  const limitOptions = [
    // The cloud reports the default only while it's the limit in use.
    { value: "default", label: balance.ownDailyCap == null ? `${credits(balance.dailyCap)} a day (default)` : "The default limit" },
    ...DAILY_LIMITS.map((n) => ({ value: String(n), label: `${credits(n)} a day` })),
    ...(balance.ownDailyCap != null && !DAILY_LIMITS.includes(balance.ownDailyCap) ? [{ value: String(balance.ownDailyCap), label: `${credits(balance.ownDailyCap)} a day` }] : []),
  ];
  return (
    <section className="billing-tile" aria-labelledby="billing-ai">
      <h3 className="billing-label" id="billing-ai">
        DenkoCut AI
      </h3>
      <p className="billing-figure">
        {COUNT.format(balance.spendable)} <span className="billing-figure-unit">{balance.spendable === 1 ? "credit left" : "credits left"}</span>
      </p>
      <div className="billing-today">
        <span className="billing-sub">
          {COUNT.format(balance.today)} of {credits(balance.dailyCap)} used today
        </span>
        <span className="billing-meter" aria-hidden>
          <span style={{ transform: `scaleX(${used})` }} />
        </span>
      </div>
      <p className="billing-sub">
        {shared ? "Everyone in the workspace spends from it. " : ""}
        {balance.topup > 0 ? `${credits(balance.topup)} ${shared ? "bought for the workspace" : "you bought"} don't expire. ` : ""}
        {billing.plan === "free" ? "" : `Included credits reset on ${day(balance.resets)}.`}
      </p>
      {theirs ? (
        <p className="billing-sub">{theirs} adds credits and sets the daily limit.</p>
      ) : billing.topups.length > 0 ? (
        <div className="billing-topups" role="group" aria-label="Add credits">
          {billing.topups.map((t) => (
            <Button
              key={t.credits}
              aria-busy={busy === `topup-${t.credits}`}
              disabled={busy !== null && busy !== `topup-${t.credits}`}
              onClick={() => onTopup(t.credits)}
            >
              Add {COUNT.format(t.credits)} · {t.price}
            </Button>
          ))}
        </div>
      ) : (
        <p className="billing-sub">DenkoCut AI and adding credits come with the paid plans.</p>
      )}
      {billing.plan !== "free" && !theirs && <SelectField label="Daily limit" options={limitOptions} value={limitValue} onChange={onLimit} />}
      {shared?.manage && <SpentBy />}
    </section>
  );
}

const SPENT_SHOWN = 5;

function SpentBy() {
  const [spent, setSpent] = useState<{ status: "loading" } | { status: "failed"; message: string } | { status: "ok"; people: Spent[] }>({ status: "loading" });
  useEffect(() => {
    let live = true;
    cloud()
      .aiSpent()
      .then((people) => live && setSpent({ status: "ok", people }))
      .catch((e: unknown) => live && setSpent({ status: "failed", message: errorText(e) }));
    return () => {
      live = false;
    };
  }, []);
  if (spent.status === "loading") return null;
  if (spent.status === "failed") return <p className="billing-sub">Couldn't load who used what. {spent.message}</p>;
  if (spent.people.length === 0) return null;
  const shown = spent.people.slice(0, SPENT_SHOWN);
  const rest = spent.people.slice(SPENT_SHOWN);
  return (
    <div className="billing-spent">
      <h4 className="billing-spent-h">Used this month</h4>
      <ul className="billing-spent-list">
        {shown.map((p) => (
          <li key={p.name} className="billing-spent-row">
            <span className="billing-spent-name">{p.name}</span>
            <span className="billing-spent-amount">{credits(p.spent)}</span>
          </li>
        ))}
        {rest.length > 0 && (
          <li className="billing-spent-row">
            <span className="billing-spent-name">{rest.length === 1 ? "1 other" : `${rest.length} others`}</span>
            <span className="billing-spent-amount">{credits(rest.reduce((sum, p) => sum + p.spent, 0))}</span>
          </li>
        )}
      </ul>
    </div>
  );
}

/** `period` is what its button buys, null for Free. */
interface Column {
  plan: Plan;
  name: string;
  price: PlanPrice;
  period: Period | null;
  ai: number | null;
  /** Sold by the seat, from this many; null for one person. */
  minSeats: number | null;
}

/** "$23.20 a month" as its figure and the words after it, so the figure can be set large. */
function splitPrice(price: string): { figure: string; unit: string } {
  const space = price.indexOf(" ");
  return space < 0 ? { figure: price, unit: "" } : { figure: price.slice(0, space), unit: price.slice(space + 1) };
}

function Plans({
  billing,
  busy,
  onChoose,
}: {
  billing: Billing;
  busy: string | null;
  onChoose: (item: { plan: Plan; period: Period; seats?: number }, done: string) => void;
}) {
  const hasYearly = billing.plans.some((p) => p.yearly !== null);
  const [group, setGroup] = useState<PlanGroupId>(() => groupOf(billing.plan));
  const [period, setPeriod] = useState<Period>(hasYearly ? "yearly" : "monthly");
  // Prices animate only when Monthly or Yearly is switched, never as the page opens.
  const [swapped, setSwapped] = useState(false);
  const sub = billing.subscription;
  // Seats to buy on each team plan: everyone already in the workspace, at least the plan's minimum.
  const [seats, setSeats] = useState<Partial<Record<Plan, number>>>({});
  const seatsOf = (c: Column) => seats[c.plan] ?? Math.max(c.minSeats ?? 1, sub?.seatsUsed ?? 0, sub?.plan === c.plan ? sub.seats : 0);
  const offered = new Map(billing.plans.map((p) => [p.plan, p]));
  // A group shows only when the cloud offers a plan in it; Free is always offered.
  const groups = PLAN_GROUPS.filter((g) => g.plans.some((plan) => plan === "free" || offered.has(plan)));
  const shown = groups.find((g) => g.id === group) ?? groups[0];
  const plans: readonly Plan[] = shown?.plans ?? [];
  const columns = plans.flatMap((plan): Column[] => {
    if (plan === "free") return [{ plan, name: "Free", price: { price: "$0", note: null }, period: null, ai: null, minSeats: null }];
    const p = offered.get(plan);
    if (!p) return [];
    // A plan sold monthly only keeps its monthly price under Yearly.
    const paid: Period = period === "yearly" && p.yearly ? "yearly" : "monthly";
    const price = paid === "yearly" && p.yearly ? p.yearly : { ...p.monthly, note: period === "yearly" ? "Paid monthly only" : p.monthly.note };
    return [{ plan, name: p.name, price, period: paid, ai: p.ai, minSeats: p.minSeats }];
  });
  const pick = recommended(billing.plan, plans, (plan) => offered.has(plan));
  const nameOf = (plan: Plan) => (plan === "free" ? "Free" : (offered.get(plan)?.name ?? plan));
  const here = (plan: Plan) => (plan === billing.plan ? "is-current" : undefined);

  /** The plan you're on, paid this way: nothing to buy. Free has no period; a plan set by hand counts either way. */
  const isYours = (c: Column) => c.plan === billing.plan && (c.period === null || !sub || sub.period === c.period);

  /** A team plan's seats: chosen here before buying, or, on the plan you're on, how many you have. */
  const seatsLine = (c: Column) => {
    if (c.minSeats === null) return null;
    if (isYours(c)) return <p className="plan-card-seats">{seatCount(seatsOf(c))}</p>;
    const used = sub?.seatsUsed ?? 0;
    return (
      <SeatStepper
        value={seatsOf(c)}
        min={Math.max(c.minSeats, used)}
        floorWhy={floorReason(c.minSeats, used, c.name)}
        onChange={(n) => setSeats((s) => ({ ...s, [c.plan]: n }))}
      />
    );
  };

  const action = (c: Column) => {
    const onIt = c.plan === billing.plan;
    if (isYours(c)) {
      return (
        <span className="plan-current">
          <Icon name="check" /> Your plan
        </span>
      );
    }
    // Going back to Free is cancelling, which happens in Manage billing.
    const paid = c.period;
    if (paid === null) return <span className="plan-current" />;
    const id = `plan-${c.plan}-${paid}`;
    const yearly = paid === "yearly";
    const label = onIt ? (yearly ? "Switch to yearly" : "Switch to monthly") : `${sub ? "Switch to" : "Choose"} ${c.name}`;
    const n = c.minSeats === null ? undefined : seatsOf(c);
    const how = yearly ? "paid yearly" : "paid monthly";
    const done = n === undefined ? `You're on ${c.name} now, ${how}.` : `You're on ${c.name} now, with ${seatCount(n)}, ${how}.`;
    return (
      <Button
        size="large"
        variant={c.plan === pick ? "plan" : "default"}
        aria-label={onIt ? `${label}: ${c.name}` : undefined}
        aria-busy={busy === id}
        disabled={busy !== null && busy !== id}
        onClick={() => onChoose(n === undefined ? { plan: c.plan, period: paid } : { plan: c.plan, period: paid, seats: n }, done)}
      >
        {label}
      </Button>
    );
  };

  return (
    <>
      <section className={swapped ? "plans swapped" : "plans"} aria-labelledby="plans-title">
        <div className="plans-head">
          <h3 className="plans-title" id="plans-title">
            {shown?.id === "teams" ? "Make videos together and approve them in one place." : "Free on your computer. Paid when it runs on ours."}
          </h3>
          <p className="plans-sub">
            {shown?.id === "teams"
              ? "Everyone in the workspace takes a seat. People watching a review link don't need one."
              : "Paid plans add our AI, review links and working with other people."}
          </p>
          <div className="plans-controls">
            {groups.length > 1 && (
              <Segmented
                label="Plans for"
                className="plans-groups"
                options={groups.map((g) => ({ value: g.id, label: g.label }))}
                value={shown?.id ?? null}
                onChange={setGroup}
              />
            )}
            {hasYearly && (
              <div className="plans-period">
                <button
                  type="button"
                  role="switch"
                  className="period-switch"
                  aria-checked={period === "yearly"}
                  aria-label="Pay yearly"
                  onClick={() => {
                    setSwapped(true);
                    setPeriod(period === "yearly" ? "monthly" : "yearly");
                  }}
                >
                  <span className="period-word" data-on={period === "monthly" || undefined}>
                    Monthly
                  </span>
                  <span className="switch" aria-hidden="true" />
                  <span className="period-word" data-on={period === "yearly" || undefined}>
                    Yearly
                  </span>
                </button>
                {billing.yearlySaving && <span className="plans-saving">{billing.yearlySaving}</span>}
              </div>
            )}
          </div>
          {sub && <p className="plans-sub">Switching charges or credits the difference for the rest of this period.</p>}
        </div>

        <div className="plan-cards" style={{ ["--cards" as string]: columns.length }}>
          {columns.map((c) => {
            const card = PLAN_CARD[c.plan];
            const { figure, unit } = splitPrice(c.price.price);
            return (
              <article
                key={c.plan}
                className={["plan-card", c.plan === pick ? "is-pick" : "", here(c.plan) ?? ""].filter(Boolean).join(" ")}
                aria-labelledby={`plan-card-${c.plan}`}
              >
                {c.plan === pick && <span className="plan-badge">Recommended</span>}
                <div className="plan-card-head">
                  <h4 className="plan-card-name" id={`plan-card-${c.plan}`}>
                    {c.name}
                  </h4>
                  <p className="plan-card-for">{PLAN_FOR[c.plan]}</p>
                </div>
                <div className="plan-card-price">
                  <p>
                    <span key={`${c.plan}-${c.period ?? "free"}`} className="plan-card-figure">
                      {figure}
                    </span>{" "}
                    {unit && <span className="plan-card-unit">{unit}</span>}
                  </p>
                  <p className="plan-card-note">{c.price.note}</p>
                </div>
                {seatsLine(c)}
                {action(c)}
                <ul className="plan-card-list">
                  {card.builds && <li className="plan-card-builds">Everything in {nameOf(card.builds)}, plus</li>}
                  {card.highlights.map((h) =>
                    h === "ai" ? (
                      <li key="ai">{aiHighlight(c.plan, c.ai)}</li>
                    ) : (
                      <li key={h.text}>{h.text}</li>
                    ),
                  )}
                </ul>
              </article>
            );
          })}
        </div>
        {shown?.id === "teams" && (
          <p className="plans-enterprise">
            <strong>Enterprise:</strong> {PLAN_CARD.enterprise.highlights.flatMap((h) => (h === "ai" ? [] : [h.text])).join(" ")}
          </p>
        )}
      </section>

      <section className="billing-compare" aria-labelledby="billing-compare">
        <h3 className="plans-compare-title" id="billing-compare">
          Compare every feature
        </h3>
        <table className="plan-table" aria-labelledby="billing-compare">
          <colgroup>
            <col className="plan-col-feature" />
            {columns.map((c) => (
              <col key={c.plan} />
            ))}
          </colgroup>
          <thead>
            <tr>
              <td className="plan-corner" />
              {columns.map((c) => (
                <th key={c.plan} scope="col" className={here(c.plan)}>
                  <span className="plan-head">
                    <span className="plan-name">{c.name}</span>
                    <span className="plan-price">{c.price.price}</span>
                  </span>
                </th>
              ))}
            </tr>
          </thead>
          {PLAN_FEATURES.map((group) => (
            <tbody key={group.title}>
              <tr className="plan-group">
                <th scope="rowgroup">{group.title}</th>
                {columns.map((c) => (
                  <td key={c.plan} className={here(c.plan)} />
                ))}
              </tr>
              {group.rows.map((row) => (
                <tr key={row.label}>
                  <th scope="row">{row.label}</th>
                  {columns.map((c) => (
                    <td key={c.plan} className={here(c.plan)}>
                      <PlanCell cell={cellFor(row, c.plan, c.ai)} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          ))}
        </table>
      </section>
    </>
  );
}

function PlanCell({ cell }: { cell: Cell }) {
  if (cell === true) {
    return (
      <>
        <Icon name="check" className="plan-yes" />
        <span className="sr-only">Included</span>
      </>
    );
  }
  if (cell === false) {
    return (
      <>
        <span className="plan-no" aria-hidden>
          –
        </span>
        <span className="sr-only">Not included</span>
      </>
    );
  }
  return <span className="plan-value">{cell}</span>;
}
