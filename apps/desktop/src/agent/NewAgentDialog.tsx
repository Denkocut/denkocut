// Keys go straight to the system keychain and are never read back. Opened for
// an agent (`dialog.agent`), it reconnects that agent instead of adding one.
// Opened from the welcome or Settings (`dialog.setup`), it connects the agent
// every new video starts with: no name or area to choose, and no terminal (its
// command is per agent).

import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import Anthropic from "@anthropic-ai/sdk";
import { listModels, NotAnAiService } from "../ai/client";
import { CLAUDE_MODELS, DEFAULT_BASE, FREE, hostOf, priceLabel, serviceName, whereWordsGo, type ModelChoice, type ProviderId } from "../ai/providers";
import { cloud, useCloudSession } from "../cloud";
import type { AiAccount, Plan } from "../cloud/types";
import { credits } from "../lib/format";
import { clearApiKey, saveApiKey } from "../keys";
import { refusalMessage } from "../lib/bridge";
import { useApp } from "../state/store";
import { Button, Tool } from "../ui/Button";
import { Spinner } from "../ui/bits";
import { ChoiceChips, Field, Segmented, SelectField } from "../ui/controls";
import { Dialog, DialogStep } from "../ui/Dialog";
import { BrandMark, type BrandName } from "../ui/Brand";
import { Icon, type IconName } from "../ui/Icon";
import { onMac } from "../ui/keys";
import { AREA_HINT, AREA_LABEL, AREAS, checkName, cliFlag, providerOf, suggestedName, terminalCommand, type Agent, type Area, type Runtime } from "./agents";
import { detectCliAgent, type CliDetection } from "./cli";
import { KIND_PROVIDER, LOCAL_APPS, localAddress, OPENROUTER_AUTO, openRouterModel, serviceAddress, kindOf, type AgentKind, type LocalAppId } from "./setup";
import { agentBySlug, agentError, chooseConnection, chooseDefaultAgent, closeNewAgent, createAgent, currentConversation, loadKeys, updateAgent, useAgent } from "./store";

type Builtin = Exclude<AgentKind, "codex">;
type Via = "here" | "terminal" | "key" | "denkocut";

const KINDS: { group: string; items: { id: AgentKind; label: string; icon: IconName; brand?: BrandName }[] }[] = [
  {
    group: "Claude and Codex",
    items: [
      { id: "claude", label: "Claude", icon: "serviceClaude", brand: "claude" },
      { id: "codex", label: "Codex", icon: "serviceTerminal", brand: "openai" },
    ],
  },
  {
    group: "Other models",
    items: [
      { id: "openrouter", label: "OpenRouter", icon: "serviceRouter", brand: "openrouter" },
      { id: "local", label: "On this computer", icon: "serviceComputer" },
    ],
  },
];

export function AgentKindList({ onPick, connected = null }: { onPick: (kind: AgentKind) => void; connected?: AgentKind | null }) {
  return (
    <div className="ag-kinds">
      {KINDS.map((g) => (
        <div key={g.group} className="ag-group" role="group" aria-label={g.group}>
          <div className="ag-glabel" aria-hidden="true">
            {g.group}
          </div>
          {g.items.map((k) => (
            <button key={k.id} type="button" className="ag-kind" onClick={() => onPick(k.id)}>
              <span className={k.brand ? "ag-kind-ic is-brand" : "ag-kind-ic"} aria-hidden="true">
                {k.brand ? <BrandMark brand={k.brand} size={20} /> : <Icon name={k.icon} size={18} />}
              </span>
              <span className="ag-kind-text">
                <span className="ag-kind-name">{k.label}</span>
                {connected === k.id && (
                  <span className="ag-kind-on">
                    <Icon name="check" size={12} />
                    Connected
                  </span>
                )}
              </span>
              <Icon name="chevronRight" className="ag-go" />
            </button>
          ))}
        </div>
      ))}
    </div>
  );
}

const KIND_LABEL: Record<AgentKind, string> = { claude: "Claude", codex: "Codex", openrouter: "OpenRouter", local: "Local model", compat: "Compatible service" };

const TITLES: Record<AgentKind, string> = {
  claude: "Connect Claude",
  codex: "Connect Codex",
  openrouter: "Connect OpenRouter",
  local: "Connect a model on this computer",
  compat: "Connect a compatible service",
};

type KeyedProvider = Exclude<ProviderId, "denkocut">;

const KEY_LABEL: Record<KeyedProvider, string> = {
  anthropic: "Anthropic API key",
  openrouter: "OpenRouter key",
  local: "Server key",
  custom: "API key or token",
};

const KEY_PLACEHOLDER: Record<KeyedProvider, string> = {
  anthropic: "sk-ant-…",
  openrouter: "sk-or-…",
  local: "Only if your server asks for one",
  custom: "The service's key",
};

const CLAUDE_CHOICES = CLAUDE_MODELS.filter((m) => m.id.endsWith("-5-5"));

const AREA_OPTIONS = AREAS.map((a) => ({ value: a, label: AREA_LABEL[a] }));

const SHELL = onMac ? "Terminal" : "PowerShell";

// From code.claude.com/docs/en/setup: the Claude app's download doesn't install a claude command.
const INSTALL: Record<"claude" | "codex", { command: string; signIn: string }> = {
  claude: { command: onMac ? "curl -fsSL https://claude.ai/install.sh | bash" : "irm https://claude.ai/install.ps1 | iex", signIn: "claude" },
  codex: { command: "npm install -g @openai/codex", signIn: "codex login" },
};

function runtimeOf(kind: AgentKind, via: Via): Runtime {
  if (kind === "claude") return via === "here" ? "claude-chat" : via === "terminal" ? "claude-terminal" : via === "denkocut" ? "denkocut" : "anthropic";
  if (kind === "codex") return via === "terminal" ? "codex-terminal" : "codex-chat";
  return kind === "compat" ? "compatible" : kind;
}

function kindOfAgent(agent: Agent): AgentKind {
  const provider = providerOf(agent.runtime);
  if (provider) return kindOf(provider);
  return agent.runtime.startsWith("codex-") ? "codex" : "claude";
}

type Probe = "checking" | ModelChoice[] | null;
type Test = { status: "idle" } | { status: "testing" } | { status: "ok"; models: ModelChoice[] } | { status: "failed"; message: string };
type Problem = { field: "name" | "key" | "address" | "model" | "form"; text: string } | null;
type Detect = { status: "checking" } | { status: "done"; result: CliDetection } | { status: "failed"; message: string };
type Account = { status: "loading" } | { status: "ok"; account: AiAccount } | { status: "failed"; message: string };

const COUNT = new Intl.NumberFormat("en-US");

function balanceLine(account: AiAccount, plan: Plan): { tone: "ok" | "warn"; text: string; plans?: boolean } {
  const { balance, shared } = account;
  if (balance.spendable <= 0) {
    if (shared && !shared.manage) return { tone: "warn", text: `Your workspace is out of DenkoCut AI credits. Ask ${shared.owner} to add more.` };
    if (plan === "free") return { tone: "warn", text: "DenkoCut AI comes with the paid plans.", plans: true };
    return { tone: "warn", text: "You're out of DenkoCut AI credits." };
  }
  return { tone: "ok", text: `${credits(balance.spendable)} left` };
}

function errorFor(provider: ProviderId, baseURL: string, error: unknown): { field: "key" | "form"; text: string } {
  const service = serviceName(provider, baseURL);
  const refused = refusalMessage(error);
  if (refused) return { field: "form", text: refused };
  if (error instanceof Anthropic.AuthenticationError || error instanceof Anthropic.PermissionDeniedError) {
    return { field: "key", text: `${service} didn't accept this key. Check it and paste it again.` };
  }
  if (error instanceof NotAnAiService) {
    return { field: "form", text: `${hostOf(baseURL)} answered, but not as an AI service. Check the address.` };
  }
  if (error instanceof Anthropic.APIConnectionError) {
    return provider === "anthropic" || provider === "openrouter"
      ? { field: "form", text: `Couldn't reach ${service}. Check the internet connection, then try again.` }
      : { field: "form", text: `Nothing answered at ${hostOf(baseURL)}. Check the address and that the server is running, then try again.` };
  }
  return { field: "form", text: `${service} returned an error: ${error instanceof Error ? error.message : String(error)}` };
}

function KeyInput({
  provider,
  saved,
  value,
  onChange,
  optional,
  error,
}: {
  provider: KeyedProvider;
  saved: boolean;
  value: string;
  onChange: (value: string) => void;
  optional?: boolean;
  error: string | null;
}) {
  const [visible, setVisible] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  if (saved) {
    return (
      <div className="ag-key-saved">
        <Icon name="check" size={14} />
        <span>{KEY_LABEL[provider]} saved in your system keychain.</span>
        <Button
          variant="ghost"
          disabled={removing ? "Removing…" : false}
          onClick={() => {
            setRemoving(true);
            clearApiKey(provider)
              .then(loadKeys)
              .then(() => setRemoveError(null))
              .catch((e: unknown) => setRemoveError(`The keychain didn't remove it: ${e instanceof Error ? e.message : String(e)}`))
              .finally(() => setRemoving(false));
          }}
        >
          Remove key
        </Button>
        {removeError && (
          <span className="field-error" role="alert">
            {removeError}
          </span>
        )}
      </div>
    );
  }
  return (
    <Field
      label={optional ? `${KEY_LABEL[provider]} (optional)` : KEY_LABEL[provider]}
      type={visible ? "text" : "password"}
      name={`${provider}-key`}
      autoComplete="off"
      autoCapitalize="none"
      autoCorrect="off"
      spellCheck={false}
      placeholder={KEY_PLACEHOLDER[provider]}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      error={error}
      hint="Saved in your system keychain. Never written to the project."
      className="mono-input"
      trailing={<Tool label={visible ? "Hide the key" : "Show the key"} icon={visible ? "eyeOff" : "eye"} pressed={visible} onClick={() => setVisible((v) => !v)} />}
    />
  );
}

function Status({ tone, children }: { tone: "ok" | "warn" | "busy"; children: ReactNode }) {
  return (
    <div className={`ag-status ${tone}`}>
      {tone === "ok" && <Icon name="check" size={14} />}
      {tone === "busy" && <Spinner small />}
      {children}
    </div>
  );
}

export function CommandBox({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 1600);
    return () => window.clearTimeout(t);
  }, [copied]);
  return (
    <div className="ag-cmd">
      <code className="ag-cmd-text">{command}</code>
      <Button
        variant="ghost"
        className="ag-copy"
        onClick={() => {
          void navigator.clipboard
            .writeText(command)
            .then(() => setCopied(true))
            .catch(() => undefined);
        }}
      >
        {copied ? "Copied" : "Copy"}
      </Button>
      <span className="sr-only" role="status">
        {copied ? "Copied the command" : ""}
      </span>
    </div>
  );
}

export function TerminalStatus({ agent }: { agent: Agent }) {
  const who = agent.runtime.startsWith("codex-") ? "Codex" : "Claude Code";
  return (
    <div className={agent.connected ? "ag-status ok" : "ag-status"} role="status">
      {agent.connected ? <Icon name="check" size={14} /> : <Spinner small />}
      {agent.connected ? `${who} connected` : `Waiting for ${who} to connect…`}
    </div>
  );
}

export function NewAgentDialog() {
  const dialog = useAgent((s) => s.dialog);
  const keys = useAgent((s) => s.keys);
  const settings = useAgent((s) => s.settings);
  const agents = useAgent((s) => s.agents);
  const editing = useAgent((s) => (s.dialog?.agent ? agentBySlug(s, s.dialog.agent) : null));
  const open = dialog !== null;
  const setup = dialog?.setup === true;

  const [step, setStep] = useState<1 | 2>(1);
  const [dir, setDir] = useState<"fwd" | "back">("fwd");
  const [kind, setKind] = useState<AgentKind>("claude");
  const [via, setVia] = useState<Via>("here");
  // Null until the person types: the field then shows the suggestion, which follows the area.
  const [name, setName] = useState<string | null>(null);
  const [area, setArea] = useState<Area>("everything");
  const [detect, setDetect] = useState<Detect>({ status: "checking" });
  const [added, setAdded] = useState<string | null>(null);
  const [key, setKey] = useState("");
  const [claudeModel, setClaudeModel] = useState("claude-opus-5-5");
  const [routerModel, setRouterModel] = useState("");
  const [app, setApp] = useState<LocalAppId>("ollama");
  const [probes, setProbes] = useState<Record<string, Probe>>({});
  const [localModel, setLocalModel] = useState("");
  const [address, setAddress] = useState("");
  const [auth, setAuth] = useState<"key" | "none">("key");
  const [compatModel, setCompatModel] = useState("");
  const [test, setTest] = useState<Test>({ status: "idle" });
  const [problem, setProblem] = useState<Problem>(null);
  const [busy, setBusy] = useState(false);
  const [account, setAccount] = useState<Account>({ status: "loading" });
  const session = useCloudSession();
  const formRef = useRef<HTMLFormElement>(null);

  const cli = kind === "claude" || kind === "codex" ? (via === "key" || via === "denkocut" ? null : kind) : null;
  const builtin: Builtin | null = kind === "codex" || cli ? null : kind;
  const viaCloud = kind === "claude" && via === "denkocut";
  const provider = viaCloud ? "denkocut" : builtin ? KIND_PROVIDER[builtin] : null;
  const keySaved = provider ? (keys?.[provider] ?? false) : false;
  const runtime = runtimeOf(kind, via);
  const addedAgent = useAgent((s) => (added ? agentBySlug(s, added) : null));

  const begin = (next: AgentKind, agent: Agent | null) => {
    setKind(next);
    setVia(
      agent
        ? agent.runtime === "denkocut"
          ? "denkocut"
          : agent.runtime.endsWith("-terminal")
            ? "terminal"
            : agent.runtime.endsWith("-chat")
              ? "here"
              : "key"
        : next === "claude" || next === "codex"
          ? "here"
          : "key",
    );
    setName(agent?.name ?? null);
    setArea(agent?.area ?? "everything");
    setAdded(null);
    setKey("");
    setProblem(null);
    setTest({ status: "idle" });
    const anthropicModel = agent?.runtime === "anthropic" || agent?.runtime === "denkocut" ? agent.model : settings.providers.anthropic.model?.id;
    setClaudeModel(CLAUDE_CHOICES.some((m) => m.id === anthropicModel) ? (anthropicModel ?? "claude-opus-5-5") : "claude-opus-5-5");
    setRouterModel(settings.providers.openrouter.model && settings.providers.openrouter.model.id !== OPENROUTER_AUTO ? settings.providers.openrouter.model.id : "");
    const preset = LOCAL_APPS.find((a) => a.baseURL === settings.providers.local.baseURL);
    setApp(next === "local" && !preset && settings.providers.local.model ? "address" : (preset?.id ?? "ollama"));
    setLocalModel(settings.providers.local.model?.id ?? "");
    setAddress(next === "compat" ? settings.providers.custom.baseURL : next === "local" && !preset ? settings.providers.local.baseURL : "");
    setAuth("key");
    setCompatModel(next === "compat" ? (settings.providers.custom.model?.id ?? "") : "");
    setStep(2);
  };

  // Each opening starts over: on step 1, on the kind asked for, or on the agent being reconnected.
  useEffect(() => {
    if (!dialog) return;
    setBusy(false);
    setProbes({});
    const agent = dialog.agent ? agentBySlug(useAgent.getState(), dialog.agent) : null;
    if (agent || dialog.kind) {
      setDir("fwd");
      begin(agent ? kindOfAgent(agent) : (dialog.kind ?? "claude"), agent);
    } else {
      setStep(1);
      setProblem(null);
      setAdded(null);
    }
    // Only the opening matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- begin is remade every render; adding it would reset the dialog's steps on every render
  }, [dialog]);

  // A step change moves focus to its heading.
  const firstStep = useRef(true);
  useEffect(() => {
    if (firstStep.current) {
      firstStep.current = false;
      return;
    }
    document.querySelector<HTMLElement>(".new-agent .dialog-title")?.focus({ preventScroll: true });
  }, [step]);

  const runDetect = (which: "claude" | "codex") => {
    setDetect({ status: "checking" });
    detectCliAgent(which)
      .then((result) => setDetect({ status: "done", result }))
      .catch((e: unknown) => setDetect({ status: "failed", message: agentError(e) }));
  };
  useEffect(() => {
    if (open && step === 2 && cli && via === "here") runDetect(cli);
  }, [open, step, cli, via]);

  const loadAccount = () => {
    setAccount({ status: "loading" });
    cloud()
      .ai()
      .then((a) => setAccount({ status: "ok", account: a }))
      .catch((e: unknown) => setAccount({ status: "failed", message: e instanceof Error ? e.message : String(e) }));
  };
  useEffect(() => {
    if (open && step === 2 && viaCloud && session.signedIn) loadAccount();
  }, [open, step, viaCloud, session.signedIn]);

  const localBase = builtin === "local" && app !== "address" ? (LOCAL_APPS.find((a) => a.id === app)?.baseURL ?? DEFAULT_BASE.local) : null;

  const probe = async (base: string) => {
    setProbes((p) => ({ ...p, [base]: "checking" }));
    let result: ModelChoice[] | null;
    try {
      result = await listModels("local", base, { timeout: 2500, maxRetries: 0 });
    } catch {
      result = null;
    }
    setProbes((p) => ({ ...p, [base]: result }));
    if (result && result.length > 0) {
      setLocalModel((m) => (result.some((x) => x.id === m) ? m : (result[0]?.id ?? "")));
    }
  };

  useEffect(() => {
    if (open && step === 2 && localBase && probes[localBase] === undefined) {
      void probe(localBase);
    }
  }, [open, step, localBase, probes]);

  const runTest = async (): Promise<ModelChoice[] | null> => {
    if (!provider) return null;
    const checked = builtin === "local" ? localAddress(address) : serviceAddress(address);
    if (!checked.ok) {
      setProblem({ field: "address", text: checked.problem });
      return null;
    }
    setProblem(null);
    setTest({ status: "testing" });
    try {
      if (builtin === "compat" && auth === "none" && keySaved) {
        await clearApiKey("custom");
      }
      if (key.trim() && (builtin === "local" || auth === "key")) {
        await saveApiKey(provider, key.trim(), builtin === "compat" ? checked.baseURL : undefined);
        setKey("");
      }
      await loadKeys();
      const models = await listModels(provider, checked.baseURL, { timeout: 10_000, maxRetries: 0 });
      const priced = builtin === "local" ? models.map((m) => ({ ...m, price: FREE })) : models;
      setTest({ status: "ok", models: priced });
      if (priced.length > 0) {
        const pick = (m: string) => (priced.some((x) => x.id === m) ? m : (priced[0]?.id ?? ""));
        if (builtin === "local") setLocalModel(pick);
        else setCompatModel(pick);
      }
      return priced;
    } catch (error) {
      const failure = errorFor(provider, checked.baseURL, error);
      // A service that answered but doesn't list its models still works; its model's name is typed.
      if (failure.field === "form" && !(error instanceof Anthropic.APIConnectionError) && !refusalMessage(error)) {
        setTest({ status: "ok", models: [] });
        return [];
      }
      setTest({ status: "failed", message: failure.text });
      return null;
    }
  };

  const others = (agents ?? []).filter((a) => a.slug !== (editing?.slug ?? added));
  const suggestion = suggestedName(KIND_LABEL[kind], area, others);
  const nameValue = name ?? suggestion;
  // Once added (a terminal agent stays open to connect), its own name isn't a clash.
  const named = setup ? ({ ok: true, name: "", slug: "" } as const) : checkName(nameValue.trim() ? nameValue : suggestion, agents ?? [], editing?.slug ?? added ?? undefined);

  let missing: string | null = null;
  const keyOk = keySaved || key.trim() !== "";
  const localProbe = localBase ? probes[localBase] : undefined;
  const appName = LOCAL_APPS.find((a) => a.id === app)?.name ?? "the server";
  const who = kind === "codex" ? "Codex" : "Claude Code";
  if (!named.ok) {
    missing = named.problem.replace(/\.$/, "");
  } else if (cli && via === "here") {
    if (detect.status === "checking") missing = `Looking for ${who}`;
    else if (detect.status === "failed" || !detect.result.found) missing = `Install ${who} first`;
    else if (!detect.result.ready) missing = detect.result.signed_in === false ? `Sign in to ${who} first` : `Update ${who} first`;
  } else if (viaCloud) {
    if (!session.signedIn) missing = "Sign in to DenkoCut first";
  } else if (builtin === "claude" || builtin === "openrouter") {
    if (!keyOk) missing = "Add the key to continue";
  } else if (builtin === "local" && localBase) {
    if (localProbe === undefined || localProbe === "checking") missing = `Looking for ${appName}`;
    else if (localProbe === null) missing = `Start ${appName} first`;
    else if (localProbe.length === 0) missing = `Add a model in ${appName} first`;
  } else if (builtin === "local" || builtin === "compat") {
    if (!address.trim()) missing = "Add the address to continue";
    else if (builtin === "compat" && auth === "key" && !keyOk) missing = "Add the key to continue";
    else if (test.status !== "ok") missing = "Test the connection to continue";
    else if (!(builtin === "local" ? localModel : compatModel).trim()) missing = "Choose a model to continue";
  }

  const save = async (model: string | null) => {
    if (!named.ok) return;
    if (setup) {
      chooseDefaultAgent(runtime, model);
    } else if (editing) {
      await updateAgent(editing.slug, {
        action: "set",
        runtime,
        area,
        model: model ?? "",
        new_name: named.name !== editing.name ? named.name : undefined,
      });
    } else {
      const made = await createAgent({ name: named.name, runtime, area, model });
      useApp.getState().setView({ agentHidden: false });
      if (via === "terminal" && cli) {
        // Stay open on the command, to watch it connect.
        setAdded(made.slug);
        return;
      }
    }
    closeNewAgent();
    window.setTimeout(() => document.getElementById("composer")?.focus(), 0);
  };

  const finish = async (model: ModelChoice, baseURL: string) => {
    if (!provider) return;
    await loadKeys();
    chooseConnection(provider, { baseURL, model });
    await save(model.id);
  };

  const add = async () => {
    if (missing) {
      const field = !named.ok ? "name" : missing.includes("key") ? "key" : missing.includes("address") ? "address" : missing.includes("model") ? "model" : "form";
      setProblem({ field, text: `${missing}.` });
      formRef.current?.querySelector<HTMLElement>("[aria-invalid='true'], input")?.focus();
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      if (!provider) {
        await save(null);
        return;
      }
      if (viaCloud) {
        // DenkoCut AI is paid in credits, not at a per-token dollar price, so the model goes without one.
        const listed = account.status === "ok" ? account.account.models : [];
        const chosen = listed.find((m) => m.id === claudeModel) ?? CLAUDE_CHOICES.find((m) => m.id === claudeModel) ?? CLAUDE_CHOICES[0];
        if (chosen) await finish({ id: chosen.id, name: chosen.name, price: null }, DEFAULT_BASE.denkocut);
        return;
      }
      if (builtin === "claude" || builtin === "openrouter") {
        const base = DEFAULT_BASE[provider];
        const typed = key.trim();
        if (typed) await saveApiKey(provider, typed);
        let listed: ModelChoice[];
        try {
          listed = await listModels(provider, base, { timeout: 15_000, maxRetries: 0 });
        } catch (error) {
          const failure = errorFor(provider, base, error);
          if (failure.field === "key" && typed) await clearApiKey(provider);
          await loadKeys();
          setProblem(failure);
          return;
        }
        setKey("");
        if (builtin === "claude") {
          const chosen = CLAUDE_CHOICES.find((m) => m.id === claudeModel) ?? CLAUDE_CHOICES[0];
          if (chosen) await finish({ id: chosen.id, name: chosen.name, price: chosen.price }, base);
          return;
        }
        const id = openRouterModel(routerModel);
        const found = listed.find((m) => m.id === id);
        if (!found && id !== OPENROUTER_AUTO) {
          await loadKeys();
          setProblem({ field: "model", text: `OpenRouter doesn't list "${id}" as a model that can use tools. Check the name, or leave it empty.` });
          return;
        }
        await finish(found ?? { id, name: "OpenRouter Auto", price: null }, base);
        return;
      }
      if (builtin === "local" && localBase) {
        const models = Array.isArray(localProbe) ? localProbe : [];
        const chosen = models.find((m) => m.id === localModel) ?? models[0];
        if (chosen) await finish({ ...chosen, price: FREE }, localBase);
        return;
      }
      const checked = builtin === "local" ? localAddress(address) : serviceAddress(address);
      if (!checked.ok) {
        setProblem({ field: "address", text: checked.problem });
        return;
      }
      const models = test.status === "ok" ? test.models : [];
      const id = (builtin === "local" ? localModel : compatModel).trim();
      const chosen = models.find((m) => m.id === id) ?? { id, name: id, price: builtin === "local" ? FREE : null };
      await finish(chosen, checked.baseURL);
    } catch (error) {
      setProblem({ field: "form", text: agentError(error) });
    } finally {
      setBusy(false);
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!busy) void add();
  };

  const conv = currentConversation(useAgent.getState(), useApp.getState().project?.path ?? null);
  const hasConversation = conv !== null && (conv.entries.length > 0 || conv.saved !== null);
  const switching = editing !== null && editing.runtime !== runtime && hasConversation;
  const footNote =
    problem?.field === "form"
      ? null
      : missing
        ? `${missing}.`
        : switching
          ? "Its next message starts a new chat. Your edit stays as it is."
          : null;

  const footer =
    step !== 2 ? undefined : addedAgent ? (
      <>
        <span className="dialog-foot-note" role="status">
          Added. It connects the first time {who} uses DenkoCut.
        </span>
        <Button variant="primary" onClick={closeNewAgent}>
          Done
        </Button>
      </>
    ) : (
      <>
        <span className="dialog-foot-note" role="status">
          {footNote}
        </span>
        <Button onClick={closeNewAgent}>Cancel</Button>
        <Button variant="primary" type="submit" form="new-agent-form" disabled={busy ? "Connecting…" : (missing ?? false)}>
          {busy ? "Connecting…" : editing ? "Save" : setup ? "Connect" : "Add agent"}
        </Button>
      </>
    );

  const testControls = (
    <div className="ag-test">
      <Button onClick={() => void runTest()} disabled={test.status === "testing" ? "Testing…" : false}>
        Test the connection
      </Button>
      <span role="status" className="ag-test-status">
        {test.status === "testing" && <Status tone="busy">Connecting…</Status>}
        {test.status === "ok" && (
          <Status tone="ok">
            {test.models.length > 0
              ? `Connected, ${test.models.length === 1 ? "1 model" : `${test.models.length} models`} available`
              : "Connected. It didn't list its models, so type the model's name."}
          </Status>
        )}
        {test.status === "failed" && <Status tone="warn">{test.message}</Status>}
      </span>
    </div>
  );

  const modelPicker = (models: ModelChoice[], value: string, onChange: (v: string) => void, placeholder: string) =>
    models.length > 0 ? (
      <SelectField label="Model" options={models.map((m) => ({ value: m.id, label: m.name }))} value={value || (models[0]?.id ?? "")} onChange={onChange} />
    ) : (
      <Field
        label="Model"
        name="agent-model"
        className="mono-input"
        autoComplete="off"
        autoCapitalize="none"
        spellCheck={false}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        error={problem?.field === "model" ? problem.text : null}
      />
    );

  const claudeChoice = CLAUDE_CHOICES.find((m) => m.id === claudeModel);
  const cloudModels = account.status === "ok" ? account.account.models : null;
  const cloudChoice = cloudModels?.find((m) => m.id === claudeModel);
  const balance = account.status === "ok" ? balanceLine(account.account, session.plan) : null;
  const viaCloudSection = viaCloud && (
    <>
      <div role="status">
        {!session.signedIn ? (
          <Status tone="warn">
            <span>DenkoCut AI runs on your DenkoCut account, with no API key.</span>
            <button type="button" className="linkbtn" onClick={() => useApp.getState().openDialog("signIn")}>
              Sign in
            </button>
          </Status>
        ) : account.status === "loading" ? (
          <Status tone="busy">Checking your DenkoCut AI balance…</Status>
        ) : account.status === "failed" ? (
          <Status tone="warn">
            <span>{account.message}</span>
            <button type="button" className="linkbtn" onClick={loadAccount}>
              Try again
            </button>
          </Status>
        ) : (
          balance && (
            <Status tone={balance.tone}>
              <span>{balance.text}</span>
              {balance.plans && (
                <button type="button" className="linkbtn" onClick={() => useApp.getState().openDialog("billing")}>
                  See plans
                </button>
              )}
            </Status>
          )
        )}
      </div>
      <SelectField
        label="Model"
        options={(cloudModels ?? CLAUDE_CHOICES).map((m) => ({ value: m.id, label: m.name }))}
        value={claudeModel}
        onChange={setClaudeModel}
      />
      {cloudChoice && (
        <p className="field-hint ag-price">
          {COUNT.format(cloudChoice.price.input)} / {COUNT.format(cloudChoice.price.output)} credits per million tokens, in and out.
        </p>
      )}
    </>
  );
  const slug = named.ok ? named.slug : (editing?.slug ?? "");

  // Just the number: the runner's version can carry the program's name ("2.1.3 (Claude Code)", "codex-cli 0.15.1").
  const versionNumber = detect.status === "done" ? /\d+(?:\.\d+)+/.exec(detect.result.version ?? "")?.[0] : undefined;
  const version = versionNumber ? ` ${versionNumber}` : "";
  const chatHere = cli && via === "here" && (
    <>
      <p className="ag-where">
        DenkoCut runs {who} for you on your own {kind === "codex" ? "Codex" : "Claude"} login. It can only use DenkoCut&rsquo;s tools.
      </p>
      <div role="status">
        {detect.status === "checking" && <Status tone="busy">Looking for {who} on this computer…</Status>}
        {detect.status === "failed" && (
          <Status tone="warn">
            <span>{detect.message}</span>
            <button type="button" className="linkbtn" onClick={() => runDetect(kind === "codex" ? "codex" : "claude")}>
              Try again
            </button>
          </Status>
        )}
        {detect.status === "done" &&
          (detect.result.found && detect.result.ready ? (
            <Status tone="ok">
              {detect.result.signed_in === true ? `Found ${who}${version} on this computer, signed in` : `Found ${who}${version} on this computer`}
            </Status>
          ) : (
            <Status tone="warn">
              {detect.result.found ? (
                <span>{detect.result.message}</span>
              ) : (
                <span>
                  {who} isn&rsquo;t on this computer. Run this in {SHELL} to install it, then run <code className="ag-inline-code">{INSTALL[cli].signIn}</code> to sign in, and try again.
                </span>
              )}
              <button type="button" className="linkbtn" onClick={() => runDetect(cli)}>
                Try again
              </button>
            </Status>
          ))}
      </div>
      {detect.status === "done" && !detect.result.found && <CommandBox command={INSTALL[cli].command} />}
    </>
  );

  const terminal = cli && via === "terminal" && (
    <>
      <p className="ag-where">For people who already work in {who}. Run this once in a terminal, then give it instructions there.</p>
      {slug ? <CommandBox command={terminalCommand(runtime, slug)} /> : <p className="field-hint">Name the agent to see its command.</p>}
      {slug && (
        <p className="field-hint">
          Using the command line instead? Add <code className="ag-inline-code">{cliFlag(slug)}</code> to every denkocut command.
        </p>
      )}
      {addedAgent ? (
        <TerminalStatus agent={addedAgent} />
      ) : (
        <div className="ag-status" role="status">
          Add the agent, and it shows as connected once {who} uses DenkoCut.
        </div>
      )}
    </>
  );

  return (
    <Dialog
      open={open}
      onClose={closeNewAgent}
      className="new-agent"
      title={step === 1 ? (setup ? "Default agent" : "New agent") : editing ? `Reconnect ${editing.name}` : TITLES[kind]}
      description={step === 1 ? "Choose where it runs." : undefined}
      onBack={
        step === 2 && !editing && !addedAgent && !(setup && dialog.kind)
          ? () => {
              setDir("back");
              setStep(1);
              setProblem(null);
            }
          : undefined
      }
      backLabel="Back to where it runs"
      footer={footer}
    >
      {step === 1 ? (
        <DialogStep step="1" direction={dir}>
          <AgentKindList
            onPick={(id) => {
              setDir("fwd");
              begin(id, null);
            }}
          />
        </DialogStep>
      ) : (
        <DialogStep step={`2-${kind}`} direction={dir}>
          <form id="new-agent-form" ref={formRef} className="ag-form" onSubmit={submit} noValidate>
            {!setup && (
            <fieldset className="ag-section" disabled={addedAgent !== null}>
              <Field
                label="Name"
                name="agent-name"
                autoComplete="off"
                spellCheck={false}
                maxLength={60}
                placeholder={suggestion}
                value={nameValue}
                onChange={(e) => {
                  setName(e.target.value);
                  if (problem?.field === "name") setProblem(null);
                }}
                error={problem?.field === "name" || (!named.ok && nameValue.trim() !== "") ? (named.ok ? null : named.problem) : null}
                hint={nameValue.trim() ? undefined : `Left empty, it’s called ${suggestion}.`}
              />
            </fieldset>
            )}

            <section className="ag-section" aria-labelledby="ag-connection">
              <h3 id="ag-connection" className="ag-h3">
                Connection
              </h3>
              {(kind === "claude" || kind === "codex") && !addedAgent && (
                <Segmented<Via>
                  label="How it connects"
                  options={
                    kind === "claude"
                      ? [
                          { value: "here", label: "Chat here" },
                          ...(setup ? [] : [{ value: "terminal" as const, label: "Your terminal" }]),
                          { value: "key", label: "Anthropic key" },
                          ...(session.available ? [{ value: "denkocut" as const, label: "DenkoCut AI" }] : []),
                        ]
                      : [
                          { value: "here", label: "Chat here" },
                          ...(setup ? [] : [{ value: "terminal" as const, label: "Your terminal" }]),
                        ]
                  }
                  value={via}
                  onChange={(v) => {
                    setVia(v);
                    setProblem(null);
                  }}
                />
              )}
              {chatHere}
              {terminal}

              {provider && <p className="ag-where">{whereWordsGo(provider, builtin === "local" ? DEFAULT_BASE.local : builtin === "compat" ? address : DEFAULT_BASE[provider])}</p>}

              {viaCloudSection}

              {builtin === "claude" && !viaCloud && (
                <>
                  <KeyInput provider="anthropic" saved={keySaved} value={key} onChange={setKey} error={problem?.field === "key" ? problem.text : null} />
                  <SelectField label="Model" options={CLAUDE_CHOICES.map((m) => ({ value: m.id, label: m.name }))} value={claudeModel} onChange={setClaudeModel} />
                  {claudeChoice && (
                    <p className="field-hint ag-price">
                      {priceLabel(claudeChoice.price)} per million tokens, in and out, billed to your key. {claudeChoice.hint}.
                    </p>
                  )}
                </>
              )}

              {builtin === "openrouter" && (
                <>
                  <KeyInput provider="openrouter" saved={keySaved} value={key} onChange={setKey} error={problem?.field === "key" ? problem.text : null} />
                  <Field
                    label="Model (optional)"
                    name="openrouter-model"
                    className="mono-input"
                    autoComplete="off"
                    autoCapitalize="none"
                    spellCheck={false}
                    placeholder="moonshotai/kimi-k2"
                    value={routerModel}
                    onChange={(e) => setRouterModel(e.target.value)}
                    error={problem?.field === "model" ? problem.text : null}
                    hint="Leave it empty and OpenRouter picks one for each request. Prices are on openrouter.ai."
                  />
                </>
              )}

              {builtin === "local" && (
                <>
                  <Segmented<LocalAppId>
                    label="Model server"
                    options={[...LOCAL_APPS.map((a) => ({ value: a.id, label: a.name })), { value: "address", label: "Another address" }]}
                    value={app}
                    onChange={(v) => {
                      setApp(v);
                      setProblem(null);
                      setTest({ status: "idle" });
                    }}
                    className="ag-apps"
                  />
                  {localBase && (
                    <>
                      {(localProbe === undefined || localProbe === "checking") && <Status tone="busy">Looking for {appName} at {hostOf(localBase)}…</Status>}
                      {localProbe === null && (
                        <Status tone="warn">
                          <span>
                            {appName} isn&rsquo;t running at {hostOf(localBase)}. {LOCAL_APPS.find((a) => a.id === app)?.fix}
                          </span>
                          <button type="button" className="linkbtn" onClick={() => void probe(localBase)}>
                            Try again
                          </button>
                        </Status>
                      )}
                      {Array.isArray(localProbe) && localProbe.length === 0 && (
                        <Status tone="warn">
                          <span>
                            {appName} is running at {hostOf(localBase)} but has no models. Add one in {appName}, then try again.
                          </span>
                          <button type="button" className="linkbtn" onClick={() => void probe(localBase)}>
                            Try again
                          </button>
                        </Status>
                      )}
                      {Array.isArray(localProbe) && localProbe.length > 0 && (
                        <>
                          <Status tone="ok">
                            Found {appName} at {hostOf(localBase)}
                          </Status>
                          <SelectField label="Model" options={localProbe.map((m) => ({ value: m.id, label: m.name }))} value={localModel || (localProbe[0]?.id ?? "")} onChange={setLocalModel} />
                          <p className="field-hint">The agent edits by calling DenkoCut&rsquo;s tools, so choose a model that supports tool use.</p>
                        </>
                      )}
                    </>
                  )}
                  {app === "address" && (
                    <>
                      <Field
                        label="Address"
                        name="agent-address"
                        inputMode="url"
                        autoComplete="off"
                        autoCapitalize="none"
                        spellCheck={false}
                        placeholder="localhost:11500"
                        value={address}
                        onChange={(e) => {
                          setAddress(e.target.value);
                          setTest({ status: "idle" });
                        }}
                        error={problem?.field === "address" ? problem.text : null}
                        hint="A port on this computer."
                      />
                      <KeyInput provider="local" saved={keys?.local ?? false} value={key} onChange={setKey} optional error={problem?.field === "key" ? problem.text : null} />
                      {testControls}
                      {test.status === "ok" && modelPicker(test.models, localModel, setLocalModel, "The model's name, as the server lists it")}
                    </>
                  )}
                </>
              )}

              {builtin === "compat" && (
                <>
                  <Field
                    label="Address"
                    name="agent-address"
                    inputMode="url"
                    autoComplete="off"
                    autoCapitalize="none"
                    spellCheck={false}
                    placeholder="https://ai.example.com"
                    value={address}
                    onChange={(e) => {
                      setAddress(e.target.value);
                      setTest({ status: "idle" });
                    }}
                    error={problem?.field === "address" ? problem.text : null}
                    hint={(() => {
                      const a = serviceAddress(address);
                      return a.ok && a.warning ? a.warning : "The base address of its Anthropic-compatible API. DenkoCut adds /v1/messages.";
                    })()}
                  />
                  <div className="field">
                    <span className="field-label">Authorization</span>
                    <Segmented<"key" | "none">
                      label="Authorization"
                      options={[
                        { value: "key", label: "API key or bearer token" },
                        { value: "none", label: "None" },
                      ]}
                      value={auth}
                      onChange={(v) => {
                        setAuth(v);
                        setTest({ status: "idle" });
                      }}
                    />
                    <span className="field-hint">
                      {auth === "key" ? "The key is sent both ways, as x-api-key and as a bearer token, so either kind works." : "Nothing is sent to sign in, and any saved key for it is removed."}
                    </span>
                  </div>
                  {auth === "key" && <KeyInput provider="custom" saved={keySaved} value={key} onChange={setKey} error={problem?.field === "key" ? problem.text : null} />}
                  {testControls}
                  {test.status === "ok" && modelPicker(test.models, compatModel, setCompatModel, "The model's name, as the service names it")}
                </>
              )}
            </section>

            {!setup && (
              <fieldset className="ag-section" disabled={addedAgent !== null}>
                <ChoiceChips<Area> label="What it works on" options={AREA_OPTIONS} value={area} onChange={setArea} hint={AREA_HINT[area]} />
              </fieldset>
            )}

            {problem?.field === "form" && (
              <p className="field-error ag-form-error" role="alert">
                {problem.text}
              </p>
            )}
          </form>
        </DialogStep>
      )}
    </Dialog>
  );
}
