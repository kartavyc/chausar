import { CreditNotice } from "./plan-credits";
import { Ellipsis } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { type Provider, asError, useAction, useHas } from "@/engine";
import type { Limit } from "@/contracts";
import { t, tn, locale } from "@/i18n";
import {
  Avatar,
  Button,
  ErrorNote,
  IconButton,
  Menu,
  type MenuItem,
  Row,
  Spinner,
  StateIcon,
  StateLabel,
  type StateWords,
  Switch,
  confirm,
  cx,
  percent,
  toast,
  toastError,
  when,
  useNow,
} from "@/kit";
import { useAsk, useAsking, works } from "./ask";
import { CodexCopies } from "./codex-copies";
import { LocalModels, isModelServer } from "./local-models";
import { ModelList } from "./model-list";
import { ProviderPromptCache } from "./prompt-cache";
import { ConnectDialog, asksFor } from "./connect";
import { connectionAgreement, useProviderAccess } from "./access-review";
import { type Next, costWords, nextFor, nextWords } from "./next";
import { useMayConnectAI, useComputer } from "./where";
import { said } from "./said";
import { defaultProtocol, protocolLine } from "./server-protocol";
import { removeWords, stopWords } from "./stopping";
import {
  isOpenCode,
  isHermes,
  isAntigravity,
  offersAcpModels,
  offersZenFree,
  AcpModels,
} from "@/features/start/opencode";

const states: StateWords = {
  ready: ["done", "Ready"],
  off: ["quiet", "Not in use"],
  needs_sign_in: ["needs", "Sign in"],
  unhealthy: ["trouble", "Not working"],
  not_installed: ["quiet", "Not installed"],
};

/** One provider: what it is, how it is, and the one thing to do about it. */
export function ProviderRow({
  p,
  main,
  plain,
  renew,
  focus,
  promptCache,
  setupCodex,
  onReady,
}: {
  p: Provider;
  /** The list it stands in says what it costs already. */
  plain?: boolean;
  /** This is the one the person most likely wants, so its button is the main one. */
  main?: boolean;
  renew?: boolean;
  focus?: boolean;
  promptCache?: boolean;
  setupCodex?: boolean;
  onReady?: (p: Provider) => void;
}) {
  const may = useMayConnectAI();
  const row = useRef<HTMLLIElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const renewal = renew && may && p.connected && p.kind === "program";
  const highlighted = renewal || focus;
  useEffect(() => {
    if (highlighted) {
      row.current?.focus({ preventScroll: true });
      row.current?.scrollIntoView({ block: "center" });
    }
  }, [highlighted]);
  const local = useHas("providers.choose_local") && isModelServer(p);
  const hasTest = useHas("providers.test");
  const hasDefault = useHas("providers.set_default");
  const openCode = hasTest && hasDefault && isOpenCode(p);
  const hermes = hasTest && hasDefault && isHermes(p);
  const antigravity = isAntigravity(p);
  const catalog = openCode || hermes || (hasTest && hasDefault && antigravity);
  const catalogModels = catalog && offersAcpModels(p);
  const checkLabel = antigravity
    ? t("Check Antigravity models")
    : hermes
      ? t("Check Hermes models")
      : t("Check OpenCode models");
  const [selectingAcp, selectAcp] = useState(false);
  const [selecting, select] = useState(false);
  const restricted = p.custom && p.kind !== "program" && p.connected && p.works_here === false;
  const server = p.custom && p.kind === "local";
  const [open, setOpen] = useState<Next | null>(null);
  const [connectionError, setConnectionError] = useState<ReturnType<typeof asError>>();
  const [models, showModels] = useState(false);
  const asking = Boolean(useAsking()[p.id]);
  const talk = useAsk();
  const detect = useAction("providers.detect");
  const choose = useAction("providers.set_default");
  const off = useAction("providers.disconnect");
  const remove = useAction("providers.remove");
  const allow = useAction("providers.allow_work");
  const access = useProviderAccess(p, may);
  const settled = (now: Provider) => {
    const next = nextFor(now);
    if (antigravity && next === "sign_in") {
      // A refused check must never start a new login on its own.
      setOpen(null);
      return;
    }
    if (catalog && offersAcpModels(now)) {
      setOpen(null);
      selectAcp(true);
      return;
    }
    if (local && (next === "test" || next === "model") && now.models.length) {
      setOpen(null);
      select(true);
      return;
    }
    if (works(now)) {
      setOpen(null);
      onReady?.(now);
    } else {
      // Chosen, and now it asks for something: go straight to that.
      setOpen(asksFor(next) ? next : null);
    }
  };
  /** Choose it. One that does things outside Chausar is started only after the person agreed. */
  const connect = async (x: Provider) => {
    if (local && x.models.length) {
      select(true);
      return;
    }
    setConnectionError(undefined);
    try {
      const now = await access.attempt(
        x,
        "connect",
        (warning) => talk.connect({ id: x.id, ...connectionAgreement(warning) }),
        opener,
      );
      if (now) settled(now);
    } catch (e) {
      setConnectionError(asError(e));
    }
  };
  // Signed in, installed or started: now it can be chosen, which is what the person came to do.
  const found = (now: Provider) => {
    const wants = nextFor(now);
    if (local && (wants === "test" || wants === "model") && now.models.length) return settled(now);
    if (asksFor(wants)) return setOpen(wants);
    // The engine asks it one question after a sign-in. Once it has answered, it is not asked again.
    if (now.connected && works(now)) return settled(now);
    setOpen(null);
    if (!talk.asking(now.id)) void connect(now);
  };
  const test = async (model?: string) => {
    try {
      const r = await talk.ask(p.id, model);
      // What went wrong stands in the row, unless the AI works and something else was the matter.
      if (!r.ok && works(r.provider)) return void toast(r.message ?? t("It did not answer"));
      settled(r.provider);
    } catch (e) {
      toastError(asError(e));
    }
  };
  const next = renewal ? "sign_in" : nextFor(p);
  const act = async (n: Next) => {
    setConnectionError(undefined);
    if (local && p.models.length && (n === "test" || n === "model")) return select(true);
    if (n === "use") return connect(p);
    if (n === "check") return detect.mutate({ id: p.id });
    if (n === "test") {
      if (catalog) return catalogModels ? selectAcp(true) : connect(p);
      void test();
    } else setOpen(n);
  };
  const menu: MenuItem[] = [
    p.connected && p.models.length > 0 && { label: t("Organise models"), onSelect: () => showModels(true) },
    p.state === "ready" &&
      !restricted &&
      (!antigravity || catalogModels) &&
      !p.default && {
        label: t("Use it unless an agent says otherwise"),
        onSelect: () => (antigravity ? selectAcp(true) : local ? select(true) : choose.mutate({ id: p.id })),
      },
    p.connected && !restricted && next !== "test" && { label: t("Test it"), onSelect: () => act("test") },
    p.kind !== "program" &&
      p.connected &&
      !restricted && {
        label: server ? t("Edit server") : t("Change the key"),
        onSelect: () => setOpen("key"),
      },
    p.connected && "separator",
    p.connected && {
      label: t("Stop using it"),
      danger: true,
      onSelect: async () => {
        const yes = await confirm({
          title: t("Stop using {name}?", { name: p.name }),
          about: stopWords(p),
          action: t("Stop using it"),
          danger: true,
        });
        if (yes) off.mutate({ id: p.id });
      },
    },
    p.custom && {
      label: t("Remove it"),
      danger: true,
      onSelect: async () => {
        if (
          await confirm({
            title: t("Remove {name}?", { name: p.name }),
            about: removeWords(),
            action: t("Remove it"),
            danger: true,
          })
        )
          remove.mutate({ id: p.id });
      },
    },
  ];
  // In use it says who is signed in; before that, what it costs. Trouble always comes first.
  const why = p.reason && said(p.name, p.reason);
  // Signing in was started and cancelled, or never finished: nothing went wrong, it is where it was
  // before. Only one that worked and stopped is trouble.
  const unfinished = p.state === "needs_sign_in" && !p.answered_at;
  const wrong = !asking && p.connected && p.state !== "ready" && !unfinished && why;
  // Not yet connected, a missing sign-in says why it is needed here.
  const pc = useComputer();
  // From another device, a sign-in is finished with a code, and the engine's computer takes over.
  const elsewhere =
    !pc.here && next === "sign_in" && !p.connected
      ? t(
          "You get a code to type on the sign-in page, in any browser. Chausar finishes signing in on the computer it runs on.",
        )
      : null;
  // The key section and the button already explain an empty key, but keep real errors.
  const needsKey = plain && next === "key" && why === t("{name} needs a key.", { name: p.name });
  const checkCatalog = catalog && !catalogModels && p.state !== "not_installed" && next !== "set_up";
  const sub = asking
    ? antigravity
      ? t("Checking Antigravity CLI")
      : hermes
        ? t("Checking Hermes")
        : t("Asking it one short question")
    : p.connected
      ? (why ?? p.account ?? costWords(p, pc.here))
      : p.note
        ? said(p.name, p.note)
        : p.state === "needs_sign_in" && why && !needsKey
          ? why
          : elsewhere
            ? elsewhere
            : plain
              ? null
              : costWords(p, pc.here);
  return (
    <>
      <Row
        ref={row}
        tabIndex={highlighted ? -1 : undefined}
        aria-label={highlighted ? p.name : undefined}
        className={cx(
          highlighted && "rounded-lg bg-accent-soft ring-2 ring-accent ring-offset-4 ring-offset-surface",
        )}
        stack
        lead={<Avatar name={p.name} size={32} />}
        title={p.name}
        sub={
          wrong ? (
            <span className="flex gap-1.5 whitespace-normal text-fg">
              <StateIcon tone="trouble" className="mt-0.5 shrink-0" /> {wrong}
            </span>
          ) : (
            sub && <span className="whitespace-normal">{sub}</span>
          )
        }
        meta={
          asking ? (
            <Spinner />
          ) : p.connected && !wrong && !unfinished ? (
            <>
              {p.default && <span>{t("Usual choice")}</span>}
              <StateLabel state={p.state} words={states} />
            </>
          ) : undefined
        }
        showActions
        actions={
          <>
            {may && catalogModels && !asking && !renewal ? (
              <Button ref={opener} kind={main ? "primary" : "plain"} onClick={() => selectAcp(true)}>
                {t("Choose a model")}
                <span className="sr-only">{p.name}</span>
              </Button>
            ) : may && checkCatalog && !asking && !renewal && (next !== "sign_in" || !p.connected) ? (
              <Button
                ref={opener}
                busy={access.pending}
                aria-haspopup="dialog"
                onClick={() => void connect(p)}
              >
                {checkLabel}
              </Button>
            ) : may &&
              local &&
              p.models.length > 0 &&
              (!next || next === "use" || next === "test" || next === "model") &&
              !asking ? (
              <Button kind={main ? "primary" : "plain"} onClick={() => select(true)}>
                {t("Choose a model")}
                <span className="sr-only">{p.name}</span>
              </Button>
            ) : (
              may &&
              next &&
              !asking &&
              !restricted && (
                <Button
                  ref={opener}
                  kind={main || renewal ? "primary" : "plain"}
                  busy={detect.isPending || access.pending}
                  aria-haspopup={
                    p.before_connect && (next === "use" || next === "sign_in") ? "dialog" : undefined
                  }
                  onClick={() => void act(next)}
                >
                  {renewal
                    ? t("Sign in again")
                    : server && next === "key"
                      ? t("Edit server")
                      : nextWords(next)}
                  <span className="sr-only">{p.name}</span>
                </Button>
              )
            )}
            {may && !setupCodex && !p.custom && p.id === "codex" && <CodexCopies p={p} />}
            {may && !access.pending && (p.connected || p.custom) && (
              <Menu
                label={t("More for {name}", { name: p.name })}
                items={menu}
                trigger={<IconButton icon={Ellipsis} label={t("More for {name}", { name: p.name })} />}
              />
            )}
          </>
        }
      >
        {connectionError && <ErrorNote error={connectionError} />}
        {may && setupCodex && (
          <div className="pb-3 pl-11 narrow:pl-0">
            <CodexCopies p={p} inline />
          </div>
        )}
        {antigravity && !asking && (
          <p className="pb-2 pl-11 text-sm text-mute narrow:pl-0">
            {p.state === "not_installed"
              ? t(
                  "Use Gemini with your Google AI plan, including Pro or Ultra. Gemini CLI and the Antigravity editor are separate.",
                )
              : next === "sign_in"
                ? t(
                    "Sign in on the computer running Chausar. Use the Google account with your AI plan and keep the code in the terminal.",
                  )
                : t(
                    "Check which models your Google AI plan offers. This uses a separate sign-in from Gemini CLI.",
                  )}
          </p>
        )}
        {hermes && p.state !== "not_installed" && !asking && (
          <p className="pb-2 pl-11 text-sm text-mute narrow:pl-0">
            {t(
              "Check the models available through your Hermes sign-ins. Change accounts in Hermes, then check again.",
            )}
          </p>
        )}
        {openCode && p.state !== "not_installed" && !asking && (
          <p className="pb-2 pl-11 text-sm text-mute narrow:pl-0">
            {offersZenFree(p)
              ? t("OpenCode Zen free models are available without an API key.")
              : t(
                  "Checking opens an empty OpenCode session. Look for models you can use without an API key.",
                )}
          </p>
        )}
        {may && checkCatalog && p.connected && next === "sign_in" && !asking && (
          <div className="pb-2 pl-11 narrow:pl-0">
            <Button busy={access.pending} aria-haspopup="dialog" onClick={() => void connect(p)}>
              {checkLabel}
            </Button>
          </div>
        )}
        {may && checkCatalog && !antigravity && p.connected && next !== "sign_in" && !asking && (
          <div className="flex flex-wrap items-center gap-2 pb-2 pl-11 narrow:pl-0">
            <Button onClick={() => void test("default")}>{t("Test configured model")}</Button>
            <span className="text-sm text-mute">
              {hermes
                ? t(
                    "Testing sends one short message to the selected model. It may cost money and stay in Hermes history.",
                  )
                : t("This test may use your OpenCode plan or key.")}
            </span>
          </div>
        )}
        {server && (
          <p className="pb-2 pl-11 text-sm text-mute narrow:pl-0">
            {protocolLine(p.protocol ?? defaultProtocol)}
          </p>
        )}
        {p.connected && <Plan p={p} />}
        {promptCache && <ProviderPromptCache p={p} />}
        {p.connected && p.manual_model && (
          <p className="pb-2 pl-11 text-sm text-mute wrap-anywhere narrow:pl-0">
            {t("Model set by you · {model}", { model: p.manual_model })}
          </p>
        )}
        {may && p.connected && p.works_here != null && (
          <div className="pb-3 pl-11 narrow:pl-0">
            <Switch
              checked={p.works_here}
              disabled={allow.isPending}
              onChange={(allowed) => allow.mutate({ id: p.id, allowed })}
              label={
                p.custom && p.kind !== "program"
                  ? t("Allow {name} in this workspace", { name: p.name })
                  : t("Let it work for this business")
              }
              hint={
                p.custom && p.kind !== "program"
                  ? t("Teammates and agents here can use this connection.")
                  : p.note && said(p.name, p.note)
              }
            />
          </div>
        )}
      </Row>
      {may && local && selecting && (
        <LocalModels
          p={p}
          close={() => select(false)}
          ready={(now) => {
            select(false);
            settled(now);
          }}
        />
      )}
      {models && <ModelList key={p.id} p={p} close={() => showModels(false)} />}
      {may && catalogModels && selectingAcp && (
        <AcpModels
          key={JSON.stringify([
            p.id,
            p.account,
            p.before_connect,
            antigravity ? p.models.map((m) => m.id) : null,
          ])}
          p={p}
          close={() => selectAcp(false)}
          check={() => {
            selectAcp(false);
            void connect(p);
          }}
          ready={(now) => {
            selectAcp(false);
            onReady?.(now);
          }}
        />
      )}
      {may && open && (
        <ConnectDialog
          key={p.id}
          p={p}
          step={open}
          opener={opener}
          onSettled={settled}
          onFound={found}
          onConnect={() => {
            setOpen(null);
            void connect(p);
          }}
          onClose={() => setOpen(null)}
        />
      )}
      {access.dialog}
    </>
  );
}

/** How much of its plan is used, as the provider tells it, and when that starts again. */
export function Plan({ p, readOnly = false }: { p: Provider; readOnly?: boolean }) {
  const now = useNow();
  const detect = useAction("providers.detect");
  const may = useMayConnectAI();
  if (!p.limits.length) return null;
  return (
    <div className={readOnly ? "flex flex-col gap-1" : "flex flex-col gap-1 pb-3 pl-11 narrow:pl-0"}>
      <ul className="nums flex flex-col gap-2 text-sm text-fg2" aria-label={t("Plan limits")}>
        {p.limits.map((l, i) => {
          const reset = l.resets_at != null && Math.abs(l.resets_at) <= 8.64e15 ? l.resets_at : null;
          const elapsed = reset != null && reset <= now;
          return (
            <li key={i} className="flex items-center gap-2">
              {!elapsed && (
                <svg viewBox="0 0 36 36" className="size-7 shrink-0" aria-hidden>
                  <circle cx="18" cy="18" r="14" fill="none" strokeWidth="4" className="stroke-line" />
                  <circle
                    cx="18"
                    cy="18"
                    r="14"
                    fill="none"
                    strokeWidth="4"
                    strokeLinecap="round"
                    transform="rotate(-90 18 18)"
                    pathLength="100"
                    strokeDasharray={Math.max(0, Math.min(l.used_percent, 100)) + " 100"}
                    className={l.used_percent >= 100 ? "stroke-fail" : "stroke-accent"}
                  />
                </svg>
              )}
              {elapsed
                ? t("{limit} reset time has passed. Check again for current usage.", { limit: span(l) })
                : reset
                  ? t("{limit}: {used} used, starts again {when}", {
                      limit: span(l),
                      used: percent(l.used_percent / 100),
                      when: new Intl.DateTimeFormat(locale(), {
                        day: "numeric",
                        month: "short",
                        hour: "numeric",
                        minute: "2-digit",
                        timeZoneName: "short",
                      }).format(reset),
                    })
                  : t("{limit}: {used} used", { limit: span(l), used: percent(l.used_percent / 100) })}
            </li>
          );
        })}
      </ul>
      <CreditNotice p={p} />
      <div className="flex flex-wrap items-center gap-2 text-sm text-mute">
        {p.checked_at && t("Checked {when}", { when: when(p.checked_at, now) })}
        {!readOnly && may && p.id === "codex" && (
          <Button size="sm" kind="ghost" busy={detect.isPending} onClick={() => detect.mutate({ id: p.id })}>
            {t("Refresh limits")}
          </Button>
        )}
      </div>
    </div>
  );
}
/**
 * The engine names a limit after its window, in English (`codex/health.rs` `limits`). Such a name is
 * said again in the person's language; one the provider named itself stays as it is.
 */
function span(l: Limit): string {
  const m = l.window_minutes;
  if (m == null) return l.name === "Plan" ? t("Plan") : l.name;
  const [english, ours] =
    m === 10_080
      ? ["Weekly", t("Weekly")]
      : m % 1440 === 0
        ? [`${m / 1440} days`, tn(m / 1440, "1 day", "{n} days")]
        : m % 60 === 0
          ? [`${m / 60} hours`, tn(m / 60, "1 hour", "{n} hours")]
          : [`${m} minutes`, tn(m, "1 minute", "{n} minutes")];
  return l.name === english ? ours : l.name;
}
