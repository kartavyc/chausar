import { useQueryClient } from "@tanstack/react-query";
import { Ellipsis } from "lucide-react";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { type Provider, asError, useAction, useHas, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Link } from "@/shell/router";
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
  Time,
  useNow,
  type StateWords,
  Switch,
  confirm,
  cx,
  toast,
  toastError,
} from "@/kit";
import { useDefaultChoice } from "./default-account";
import { Plan } from "./plan";
import { accountCheck } from "./plan-window";
import { hasRoute } from "@/features/start/route";
import { isCodexAccount } from "./plan-credits";
import { useAsk, useAsking, works } from "./ask";
import { OpenCodeCopies } from "./opencode-copies";
import { CodexCopies } from "./codex-copies";
import { LocalModels, isModelServer } from "./local-models";
import { ModelList } from "./model-list";
import { ProviderSummarySettings } from "./chat-summary-settings";
import { ProviderPromptCache } from "./prompt-cache";
import { ConnectDialog, asksFor } from "./connect";
import { connectionAgreement, useProviderAccess } from "./access-review";
import { type Next, costWords, nextFor, nextWords } from "./next";
import { useMayConnectAI, useComputer } from "./where";
import { said } from "./said";
import { defaultProtocol, protocolLine } from "./server-protocol";
import { deadline, impact, reviewedConnection, savedAccount } from "./continuity";
import { removeWords, stopWords } from "./stopping";
import {
  isOpenCode,
  isHermes,
  isAntigravity,
  offersAcpModels,
  offersZenFree,
  AcpModels,
} from "@/features/start/opencode";

import { GoDialog, isGo } from "@/features/start/opencode-key";

export { Plan };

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
  settings,
  label = p.name,
  business,
  usageLabel,
  setupCodex,
  setupOpenCode,
  onSetup,
  onPick,
  onReady,
}: {
  p: Provider;
  /** The list it stands in says what it costs already. */
  plain?: boolean;
  /** This is the one the person most likely wants, so its button is the main one. */
  main?: boolean;
  renew?: boolean;
  focus?: boolean;
  settings?: boolean;
  label?: string;
  business?: string;
  usageLabel?: string;
  setupCodex?: boolean;
  setupOpenCode?: boolean;
  /** Keep this row in its original settings section while a dialog is open. */
  onSetup?: (p: Provider | null) => void;
  onPick?: (p: Provider) => void;
  onReady?: (p: Provider) => void;
}) {
  const workspace = useWorkspace();
  const shown = label === p.name ? p : { ...p, name: label };
  const go = isGo(p);
  const namedCodex = p.custom && isCodexAccount(p);
  const may = useMayConnectAI() && (!go || !!p.work_revision);
  const row = useRef<HTMLLIElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const due = may && p.kind === "program" ? deadline(p) : undefined;
  // A stale notification link cannot ask for a second renewal after the login changed.
  const renewal = !!due;
  const highlighted = (renew && renewal) || focus;
  useEffect(() => {
    if (highlighted) {
      row.current?.focus({ preventScroll: true });
      row.current?.scrollIntoView?.({ block: "center" });
    }
  }, [highlighted]);
  const local = useHas("providers.choose_local") && isModelServer(p);
  const canRefresh = useHas("providers.detect");
  const refreshList =
    may && settings && p.connected && !p.models.length && p.state === "ready" && p.works_here !== false;
  const listed =
    p.connected && p.state !== "needs_sign_in" && p.state !== "not_installed" && p.models.length > 0;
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
  const restricted = (go || p.custom) && p.kind !== "program" && p.connected && p.works_here === false;
  const server = p.custom && p.kind === "local";
  const [open, setOpen] = useState<Next | null>(null);
  const [connectionError, setConnectionError] = useState<ReturnType<typeof asError>>();
  const [models, showModels] = useState(false);
  const progress = useAsking()[p.id];
  const asking = Boolean(progress);
  const editing = may && (!!open || selecting || selectingAcp);
  const holdRow = useEffectEvent(() => onSetup?.(p));
  useLayoutEffect(() => {
    if (!editing || !onSetup) return;
    holdRow();
    return () => onSetup(null);
  }, [editing, onSetup]);
  const talk = useAsk();
  const detect = useAction("providers.detect", {
    quiet: true,
    onSuccess: () => refreshAccount(),
  });
  const choose = useDefaultChoice();
  const cache = useQueryClient();
  const refreshAccount = () => cache.invalidateQueries({ queryKey: ["providers.list"] });
  const expiry = due ? p.continuity?.expires_at : undefined;
  useEffect(() => {
    if (!expiry) return;
    // Expiry alone produces no provider event. Retire the old review and its action.
    const timer = setTimeout(
      () => void cache.invalidateQueries({ queryKey: ["providers.list"] }),
      Math.max(0, expiry - Date.now()),
    );
    return () => clearTimeout(timer);
  }, [cache, expiry]);
  const off = useAction("providers.disconnect");
  const remove = useAction("providers.remove");
  const allow = useAction("providers.allow_work", { quiet: true });
  const allowWork = async (allowed: boolean) => {
    setConnectionError(undefined);
    try {
      // Turning off remains immediate. Giving native tools ongoing access
      // to this business is separate from agreeing to one connection test.
      if (allowed && p.kind === "program" && (p.note || p.before_connect)) {
        await access.attempt(p, "allow", () =>
          allow.mutateAsync({ id: p.id, allowed, reviewed: p.work_revision ?? undefined }),
        );
      } else
        await allow.mutateAsync({
          id: p.id,
          allowed,
          ...(go ? { reviewed: p.work_revision ?? undefined } : {}),
        });
    } catch (e) {
      setConnectionError(asError(e));
    }
  };
  const access = useProviderAccess(p, may, label);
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
        (warning) => talk.connect({ id: x.id, ...connectionAgreement(warning), ...reviewedConnection(x) }),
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
    if (now.connected && (now.state === "ready" || now.state === "unhealthy")) return settled(now);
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
  // An installed program can be signed in before it has answered a single message.
  const untested = p.connected && p.state === "ready" && !p.answered_at;
  const next = go
    ? !p.connected || p.state === "needs_sign_in"
      ? "key"
      : p.state !== "ready"
        ? "test"
        : null
    : renewal
      ? "sign_in"
      : untested && hasTest
        ? "test"
        : nextFor(p);
  const act = async (n: Next) => {
    setConnectionError(undefined);
    if (go) return setOpen(n);
    if (local && p.models.length && (n === "test" || n === "model")) return select(true);
    if (n === "use") return connect(p);
    if (n === "check") return detect.mutate({ id: p.id });
    if (n === "test") {
      if (namedCodex && !p.works_here) return connect(p);
      if (catalog) return catalogModels ? selectAcp(true) : connect(p);
      void test();
    } else setOpen(n);
  };
  const menu: MenuItem[] = [
    settings &&
      canRefresh &&
      works(p) &&
      !refreshList &&
      !isCodexAccount(p) && {
        label: t("Check connection"),
        onSelect: () => detect.mutate({ id: p.id }),
      },
    listed && { label: t("Organise models"), onSelect: () => showModels(true) },
    works(p) &&
      !onPick &&
      hasDefault &&
      (catalog || local || !choose.guarded || !!p.backup_revision) &&
      !restricted &&
      (!catalog || catalogModels) &&
      !p.default && {
        label: t("Use it unless an agent says otherwise"),
        onSelect: () =>
          catalog ? selectAcp(true) : local ? select(true) : choose.submit(p, { provider_id: p.id }),
      },
    p.connected &&
      !restricted &&
      !(namedCodex && !p.works_here) &&
      !next && {
        label: t("Test it"),
        hint: t("One short test may cost money."),
        onSelect: () => act("test"),
      },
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
          title: t("Stop using {name}?", { name: label }),
          about: [
            savedAccount(p),
            impact(p, "stop"),
            namedCodex &&
              t(
                "This keeps its Codex sign-in and history here. Reconnecting requires fresh workspace access.",
              ),
            stopWords(p),
          ]
            .filter(Boolean)
            .join(" "),
          action: t("Stop using it"),
          danger: true,
        });
        if (yes) off.mutate({ id: p.id, ...reviewedConnection(p) }, { onError: refreshAccount });
      },
    },
    p.custom && {
      label: t("Remove it"),
      danger: true,
      onSelect: async () => {
        if (
          await confirm({
            title: t("Remove {name}?", { name: label }),
            about: [
              savedAccount(p),
              impact(p, "stop"),
              namedCodex &&
                t(
                  "This deletes only this account’s local Codex sign-in and history. Your chats in Chausar remain.",
                ),
              removeWords(),
            ]
              .filter(Boolean)
              .join(" "),
            action: t("Remove it"),
            danger: true,
          })
        )
          remove.mutate({ id: p.id, ...reviewedConnection(p) }, { onError: refreshAccount });
      },
    },
  ];
  // In use it says who is signed in; before that, what it costs. Trouble always comes first.
  const why = p.reason && said(p.name, p.reason);
  // Signing in was started and cancelled, or never finished: nothing went wrong, it is where it was
  // before. Only one that worked and stopped is trouble.
  const unfinished = p.state === "needs_sign_in" && !p.answered_at;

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
  const status =
    progress === "test"
      ? t("Asking it one short question")
      : progress === "allow"
        ? t("Updating allowed addresses")
        : progress || detect.isPending
          ? t("Checking the connection to {name}", { name: label })
          : choose.pending
            ? t("Saving your usual AI…")
            : allow.isPending
              ? t("Updating access for {workspace}", { workspace: business ?? workspace.name })
              : null;
  const wrong = !status && p.connected && p.state !== "ready" && !unfinished && why;
  const sub =
    status ??
    (p.connected
      ? (why ?? (!p.account && costWords(p, pc.here)))
      : p.note
        ? said(p.name, p.note)
        : p.state === "needs_sign_in" && why && !needsKey
          ? why
          : elsewhere
            ? elsewhere
            : plain
              ? null
              : costWords(p, pc.here));
  return (
    <>
      <Row
        ref={row}
        id={settings ? "connection-" + p.id : undefined}
        tabIndex={settings || highlighted ? -1 : undefined}
        aria-label={highlighted ? label : undefined}
        className={cx(
          "[&>div:first-child>span:first-child]:narrow:hidden [&>div:first-child]:gap-2.5 [&>div:first-child]:narrow:gap-2",
          settings &&
            "[&>div:first-child]:flex-wrap [&>div:first-child>div:first-of-type]:min-w-36 [&>div:first-child>div:last-child]:flex-wrap [&>div:first-child>div:last-child]:max-w-full",
          highlighted && "rounded-lg bg-accent-soft ring-2 ring-accent ring-offset-4 ring-offset-surface",
        )}
        stack
        lead={<Avatar name={p.name} size={32} />}
        title={<bdi className="whitespace-normal wrap-anywhere">{label}</bdi>}
        sub={
          wrong ? (
            <span className="flex gap-1.5 whitespace-normal text-fg wrap-anywhere">
              <StateIcon tone="trouble" className="mt-0.5 shrink-0" /> {wrong}
            </span>
          ) : (
            sub && (
              <span role={status ? "status" : undefined} className="whitespace-normal wrap-anywhere">
                {sub}
              </span>
            )
          )
        }
        meta={
          status ? (
            <Spinner />
          ) : p.kind === "program" && p.state === "needs_sign_in" && !wrong && !why ? (
            <span>{t("Sign-in needed")}</span>
          ) : detect.error ? (
            <span>{t("Check failed")}</span>
          ) : untested ? (
            <span>{t("Not tested")}</span>
          ) : p.connected && !wrong && !unfinished ? (
            <>
              {p.state === "ready" && p.works_here === false ? (
                <span>{t("Access off")}</span>
              ) : (
                <>
                  {p.default && <span>{t("Usual choice")}</span>}
                  <StateLabel state={p.state} words={states} />
                </>
              )}
            </>
          ) : undefined
        }
        showActions
        actions={
          <>
            {may && catalogModels && !asking && !renewal ? (
              <Button ref={opener} kind={main ? "primary" : "plain"} onClick={() => selectAcp(true)}>
                {t("Choose a model")}
                <span className="sr-only">{label}</span>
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
                <span className="sr-only">{label}</span>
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
                  <span className="sr-only">{label}</span>
                </Button>
              )
            )}
            {may &&
              onPick &&
              !local &&
              !catalog &&
              hasDefault &&
              (listed || hasRoute(p)) &&
              works(p) &&
              !p.default &&
              !asking &&
              !next && (
                <Button aria-haspopup="dialog" onClick={() => onPick(p)}>
                  {t("Choose as default")}
                  <span className="sr-only">{label}</span>
                </Button>
              )}
            {may && openCode && !setupOpenCode && <OpenCodeCopies p={p} />}
            {may && !setupCodex && !p.custom && p.id === "codex" && <CodexCopies p={p} />}
            {may && !status && !access.pending && (p.connected || p.custom) && (
              <Menu
                label={t("More for {name}", { name: label })}
                items={menu}
                trigger={<IconButton icon={Ellipsis} label={t("More for {name}", { name: label })} />}
              />
            )}
          </>
        }
      >
        {!asking && p.account && p.state !== "needs_sign_in" && p.state !== "not_installed" && (
          <p className="pb-2 pl-11 text-sm text-fg2 wrap-anywhere narrow:pl-0">
            {t("Account · {account}", { account: p.account })}
          </p>
        )}
        {settings && !status && works(p) && <LastReply at={p.answered_at} />}
        {due && <p className="pb-2 pl-11 text-sm text-fg2 narrow:pl-0">{due}</p>}
        {detect.error && <ErrorNote error={detect.error} onRetry={() => detect.mutate({ id: p.id })} />}
        {choose.error}
        {connectionError && <ErrorNote error={connectionError} />}
        {may && openCode && setupOpenCode && (
          <div className="pb-2 pl-11 narrow:pl-0">
            <OpenCodeCopies p={p} inline />
          </div>
        )}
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
              ? t("OpenCode Zen lists models without a key. Check current prices before testing.")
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
        {may && p.connected && p.works_here != null && !(namedCodex && unfinished) && (
          <div className="pb-3 pl-11 narrow:pl-0">
            {!namedCodex && !p.works_here && p.answered_at && p.state === "ready" && (
              <p role="status" className="mb-2 text-sm text-fg2">
                {t("The model answered. Allow access here to chat, or choose another AI.")}
              </p>
            )}
            <p className="mb-1 text-sm text-fg2 wrap-anywhere">
              {p.works_here
                ? t("Allowed in {workspace}", { workspace: business ?? workspace.name })
                : t("Access is off in {workspace}", { workspace: business ?? workspace.name })}
            </p>
            <Switch
              checked={p.works_here}
              disabled={
                !!status ||
                access.pending ||
                (p.kind === "program" &&
                  !p.works_here &&
                  ((namedCodex && (!p.work_revision || !p.answered_at || p.state !== "ready")) ||
                    p.state === "needs_sign_in" ||
                    p.state === "not_installed"))
              }
              onChange={(allowed) => void allowWork(allowed)}
              label={
                namedCodex || ((go || p.custom) && p.kind !== "program")
                  ? t("Allow {name} in this workspace", { name: label })
                  : t("Let it work for this business")
              }
              hint={
                (go || p.custom) && p.kind !== "program"
                  ? t("Teammates and agents here can use this connection.")
                  : p.note && said(p.name, p.note)
              }
            />
          </div>
        )}
        {p.connected && !status && !detect.error && <Plan p={p} />}
        {may && p.connected && (usageLabel || refreshList) && (
          <div className="flex flex-wrap items-center gap-3 pb-3 pl-11 text-sm narrow:pl-0">
            {refreshList && (
              <>
                <span className="text-fg2 wrap-anywhere">
                  {t("{name} does not list its models.", { name: p.name })}
                </span>
                {canRefresh && (
                  <Button
                    size="sm"
                    busy={detect.isPending}
                    disabled={asking}
                    onClick={() => detect.mutate({ id: p.id })}
                  >
                    {t("Refresh list")}
                  </Button>
                )}
              </>
            )}
            {usageLabel && (
              <Link
                className="text-accent-text hover:underline wrap-anywhere"
                to={"/settings/usage?" + new URLSearchParams({ provider: p.id })}
              >
                {t("View usage for {account}", { account: usageLabel })}
              </Link>
            )}
          </div>
        )}

        {p.connected && p.manual_model && (
          <p className="pb-2 pl-11 text-sm text-mute wrap-anywhere narrow:pl-0">
            {t("Model set by you · {model}", { model: p.manual_model })}
          </p>
        )}
        {settings && !(namedCodex && unfinished) && (p.connected || p.prompt_cache?.mode) && (
          <details className="pb-3 pl-11 text-sm text-fg2 narrow:pl-0">
            <summary className="cursor-pointer font-medium wrap-anywhere">
              {t("Connection details")}
              <span className="sr-only"> · {label}</span>
              {listed && (
                <span className="ml-2 font-normal">
                  {tn(p.models.length, "1 model listed", "{n} models listed")}
                </span>
              )}
            </summary>
            <div className="mt-2 grid gap-1 [&>div]:pl-0">
              {may && p.connected && p.state === "ready" && p.works_here !== false && !asking && (
                <ProviderSummarySettings p={shown} business={business} />
              )}
              <ProviderPromptCache p={shown} business={business} />
            </div>
          </details>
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
      {may && listed && models && <ModelList key={p.id} p={shown} close={() => showModels(false)} />}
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
            if (works(now)) onReady?.(now);
          }}
        />
      )}
      {may && go && open && (
        <GoDialog p={p} test={open === "test"} close={() => setOpen(null)} ready={settled} />
      )}
      {may && !go && open && (
        <ConnectDialog
          key={`connect-dialog:${p.id}`}
          label={label}
          business={business}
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

function LastReply({ at }: { at: Provider["answered_at"] }) {
  const { checked } = accountCheck(at, useNow());
  return checked == null ? null : (
    <p className="pb-2 pl-11 text-xs text-mute narrow:pl-0">
      {t("Last reply")} · <Time at={checked} />
    </p>
  );
}
