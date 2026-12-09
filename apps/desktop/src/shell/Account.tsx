// SPDX-License-Identifier: AGPL-3.0-only
// The sign-in token never reaches this side (cloud.rs).
// A workspace invite waiting for the person opens once on its own after
// signing in, and stays in the menu until it's answered: joining only ever
// happens here, by choice.

import { useEffect, useRef, useState, type FormEvent } from "react";
import { cloud, devSignInCode, refreshSession, seePlans, useCloudBuilt, useCloudSession } from "../cloud";
import { avatarHue, readEmail } from "../cloud/rules";
import type { BrowserSignIn } from "../cloud/types";
import { useApp } from "../state/store";
import { errorText } from "../state/tasks";
import { Avatar } from "../ui/bits";
import { BrandMark } from "../ui/Brand";
import { Button } from "../ui/Button";
import { Dialog, DialogStep } from "../ui/Dialog";
import { Menu } from "../ui/Menu";
import "../styles/cloud.css";

const PROVIDERS: { id: BrowserSignIn; label: string }[] = [
  { id: "google", label: "Continue with Google" },
  { id: "github", label: "Continue with GitHub" },
];

export function SignInDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [step, setStep] = useState<"start" | "code">("start");
  const [dir, setDir] = useState<"fwd" | "back">("fwd");
  const [email, setEmail] = useState("");
  const [code, setCode] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [waiting, setWaiting] = useState<BrowserSignIn | null>(null);
  const [said, setSaid] = useState("");
  const emailRef = useRef<HTMLInputElement>(null);
  const codeRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setStep("start");
    setDir("fwd");
    setCode("");
    setProblem(null);
    setBusy(false);
    setWaiting(null);
    setSaid("");
  }, [open]);

  // Moving between steps lands in the step's field; on opening, data-autofocus puts it in the email field.
  const stepped = useRef(step);
  useEffect(() => {
    if (stepped.current === step) return;
    stepped.current = step;
    (step === "code" ? codeRef : emailRef).current?.focus();
  }, [step]);

  const close = () => {
    if (waiting) cloud().cancelBrowserSignIn();
    onClose();
  };

  const signedIn = async () => {
    await refreshSession();
    onClose();
  };

  const browser = async (provider: BrowserSignIn) => {
    if (busy || waiting) return;
    setProblem(null);
    setWaiting(provider);
    try {
      const session = await cloud().signInInBrowser(provider);
      if (session) await signedIn();
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setWaiting(null);
    }
  };

  const sendCode = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy) return;
    const check = readEmail(email);
    if (check.problem) {
      setProblem(check.problem);
      emailRef.current?.focus();
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      await cloud().sendCode(check.email);
      setEmail(check.email);
      if (step === "code") {
        setSaid(`A new code is on its way to ${check.email}.`);
        codeRef.current?.focus();
      } else {
        setDir("fwd");
        setStep("code");
      }
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const verify = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const digits = code.replace(/\D/g, "");
    if (digits.length !== 6) {
      setProblem("Type the 6-digit code from the email.");
      codeRef.current?.focus();
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      await cloud().verifyCode(email, digits);
      await signedIn();
    } catch (e) {
      setProblem(errorText(e));
      codeRef.current?.focus();
    } finally {
      setBusy(false);
    }
  };

  const error = problem && (
    <p id="sign-in-error" className="field-error">
      {problem}
    </p>
  );

  return (
    <Dialog
      open={open}
      onClose={close}
      title={step === "start" ? "Sign in to DenkoCut cloud" : "Check your email"}
      description={step === "start" ? "Your footage and projects stay on this computer." : undefined}
      width={400}
      className="sign-in"
      onBack={
        step === "code"
          ? () => {
              setDir("back");
              setStep("start");
              setProblem(null);
              setCode("");
            }
          : undefined
      }
      backLabel="Use a different email address"
    >
      {step === "start" ? (
        <DialogStep step="start" direction={dir}>
          <div className="sign-in-providers">
            {waiting ? (
              <div className="sign-in-waiting" role="status">
                <p>Finish signing in in your browser.</p>
                <Button onClick={() => cloud().cancelBrowserSignIn()}>Cancel</Button>
              </div>
            ) : (
              PROVIDERS.map((p) => (
                <Button key={p.id} className="sign-in-provider" onClick={() => void browser(p.id)}>
                  <BrandMark brand={p.id} size={16} />
                  {p.label}
                </Button>
              ))
            )}
          </div>
          <div className="sign-in-or" aria-hidden="true">
            or
          </div>
          <form className="sign-in-form" onSubmit={(e) => void sendCode(e)} noValidate>
            <label className="field-label" htmlFor="sign-in-email">
              Email
            </label>
            <input
              ref={emailRef}
              id="sign-in-email"
              data-autofocus
              className="field-input"
              type="email"
              name="email"
              inputMode="email"
              autoComplete="email"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              placeholder="name@company.com"
              aria-invalid={problem ? true : undefined}
              aria-describedby={problem ? "sign-in-error" : undefined}
              value={email}
              onChange={(e) => setEmail(e.target.value)}
            />
            {error}
            <Button variant="primary" type="submit" aria-disabled={busy || waiting ? true : undefined}>
              {busy ? "Sending…" : "Email me a code"}
            </Button>
          </form>
        </DialogStep>
      ) : (
        <DialogStep step="code" direction={dir}>
          <form className="sign-in-form" onSubmit={(e) => void verify(e)} noValidate>
            <label className="field-label" htmlFor="sign-in-code">
              Code
            </label>
            <p id="sign-in-sent" className="field-hint">
              Sent to {email}. It works for 10 minutes.
              {devSignInCode() && ` In the preview, it's ${devSignInCode()}.`}
            </p>
            <input
              ref={codeRef}
              id="sign-in-code"
              className="field-input sign-in-code"
              type="text"
              name="one-time-code"
              inputMode="numeric"
              autoComplete="one-time-code"
              maxLength={7}
              placeholder="123456"
              aria-invalid={problem ? true : undefined}
              aria-describedby={problem ? "sign-in-sent sign-in-error" : "sign-in-sent"}
              value={code}
              onChange={(e) => setCode(e.target.value)}
            />
            {error}
            <Button variant="primary" type="submit" aria-disabled={busy ? true : undefined}>
              {busy ? "Signing in…" : "Sign in"}
            </Button>
            <Button variant="ghost" type="button" className="sign-in-resend" onClick={() => void sendCode()}>
              Send a new code
            </Button>
          </form>
        </DialogStep>
      )}
      <span className="sr-only" role="status">
        {said}
      </span>
    </Dialog>
  );
}

/** Closing it answers neither. */
export function InviteDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const invite = useCloudSession().invite ?? null;
  const [busy, setBusy] = useState<"join" | "decline" | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (open) setProblem(null);
  }, [open]);
  // Answered here or elsewhere: nothing left to ask.
  useEffect(() => {
    if (open && !invite && busy === null) onClose();
  }, [open, invite, busy, onClose]);

  const answer = async (accept: boolean) => {
    if (busy) return;
    setBusy(accept ? "join" : "decline");
    setProblem(null);
    try {
      await cloud().answerInvite(accept);
      await refreshSession();
      onClose();
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  if (!invite) return null;
  const { from, role, client } = invite;
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={client ? `Join ${client}'s workspace?` : `Join ${from.name}'s workspace?`}
      description={`${from.name} (${from.email}) invited you to ${role === "edit" ? "edit" : "review"} videos${client ? ` for ${client}` : ""}.`}
      width={440}
      footer={
        <>
          <Button onClick={() => void answer(false)} disabled={busy === "decline" ? "Declining…" : busy !== null}>
            Decline
          </Button>
          <Button variant="primary" onClick={() => void answer(true)} disabled={busy === "join" ? "Joining…" : busy !== null}>
            Join workspace
          </Button>
        </>
      }
    >
      <p className="invite-body">
        You&rsquo;ll work on {from.name}&rsquo;s plan. Videos you share from then on are kept in the workspace, where everyone in it can open them. You can leave at any time.
      </p>
      {problem && (
        <p className="field-error" role="alert">
          {problem}
        </p>
      )}
    </Dialog>
  );
}

/** Workspaces whose invite already opened on its own in this window, so closing it isn't undone. */
const offered = new Set<string>();

/**
 * The top bar's account control: Sign in, or your avatar with a menu. Both
 * are one button, so focus coming back from the sign-in dialog lands on the
 * avatar that replaced Sign in.
 */
export function AccountButton() {
  const session = useCloudSession();
  const built = useCloudBuilt();
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const invite = session.signedIn ? (session.invite ?? null) : null;

  useEffect(() => {
    if (!invite || offered.has(invite.workspace)) return;
    offered.add(invite.workspace);
    useApp.getState().openDialog("invite");
  }, [invite]);

  if (!session.available && !built) return null;
  const user = session.signedIn ? session.user : null;
  return (
    <>
      <button
        ref={button}
        type="button"
        className={user ? "account-btn" : "btn ghost"}
        aria-label={user ? `Account, ${user.name}` : undefined}
        aria-haspopup={user ? "menu" : "dialog"}
        aria-expanded={user ? menu !== null : undefined}
        data-tip={user?.email}
        onClick={(e) => {
          if (!user) useApp.getState().openDialog("signIn");
          else setMenu(menu ? null : { keyboard: e.detail === 0 });
        }}
      >
        {user ? <Avatar name={user.name} hue={avatarHue(user.color, user.id)} /> : "Sign in"}
      </button>
      {user && (
        <Menu
          open={menu !== null}
          anchor={button}
          side="bottom-end"
          label="Account"
          openedWithKeyboard={menu?.keyboard}
          onClose={() => setMenu(null)}
          items={[
            { kind: "group", label: user.email },
            ...(invite ? [{ kind: "item" as const, id: "invite", label: `Invite from ${invite.from.name}`, onSelect: () => useApp.getState().openDialog("invite") }] : []),
            { kind: "item", id: "plans", label: "Plans and billing", onSelect: () => void seePlans() },
            { kind: "separator" },
            {
              kind: "item",
              id: "sign-out",
              label: "Sign out",
              onSelect: () => {
                void cloud()
                  .signOut()
                  .finally(() => void refreshSession());
              },
            },
          ]}
        />
      )}
    </>
  );
}
