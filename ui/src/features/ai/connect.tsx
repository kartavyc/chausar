/** The dialog for a provider that needs something from the person: a key, a sign-in, or an install. */
import { useMutation } from "@tanstack/react-query";
import { type FormEvent, type RefObject, useRef, useEffect, useEffectEvent, useState } from "react";
import {
  asError,
  type EngineError,
  type Output,
  type Provider,
  useAction,
  useCall,
  useCurrentServer,
  useOp,
} from "@/engine";
import type { SignIn } from "@/contracts";
import { t } from "@/i18n";
import { Button, Code, CopyButton, Dialog, ErrorNote, Field, Input, Select, Spinner } from "@/kit";
import { useModelDefault } from "./default-review";
import { isModelServer } from "./local-models";
import { ManualModel, useAccountSetup } from "./accounts";
import { useAsk, useAsking } from "./ask";
import { type Next, nextFor } from "./next";
import { modelOptions, modelValue } from "./catalogue";
import { ArrangeModels, capabilities, useModelList } from "./model-list";
import { said as engine } from "@/i18n/said";
import { said } from "./said";
import { defaultProtocol, keyFormat, protocolLine } from "./server-protocol";
import { connectionAgreement, useProviderAccess } from "./access-review";
import { continuity, impact, reviewedConnection, savedAccount } from "./continuity";
import { useMayConnectAI } from "./where";

type Props = {
  p: Provider;
  step: Next;
  label?: string;
  business?: string;
  opener?: RefObject<HTMLButtonElement | null>;
  /** It was chosen and asked, however that went. */
  onSettled: (p: Provider) => void;
  /** It is there now and can be chosen. */
  onFound: (p: Provider) => void;
  /** The person did what a command said: connect it, which asks first where that is needed. */
  onConnect: () => void;
  onClose: () => void;
};

export function ConnectDialog({
  p: given,
  step,
  label,
  business,
  opener,
  onSettled,
  onFound,
  onConnect,
  onClose,
}: Props) {
  // The provider may finish elsewhere, in a browser or a terminal. The engine says when it has.
  const live = useOp("providers.list", {}).data?.find((x) => x.id === given.id);
  const p = live ?? given;
  const done = useEffectEvent(() => onFound(p));
  const there = (x: Provider) => !asksFor(nextFor(x));
  // Against how it was when this opened: what the row hands down changes in the same moment as `live`.
  const [before] = useState(() => there(given));
  const ready = step !== "key" && there(p) && !before;
  useEffect(() => {
    if (step !== "sign_in" && step !== "model" && ready) done();
  }, [ready, step]);
  if (step === "key")
    return <KeyDialog p={p} label={label} business={business} onSettled={onSettled} onClose={onClose} />;
  if (step === "sign_in")
    return (
      <SignInDialog
        p={p}
        label={label}
        opener={opener}
        ready={ready}
        onFound={onFound}
        onConnect={onConnect}
        onClose={onClose}
      />
    );
  if (step === "model")
    return (
      <ModelDialog
        key={p.continuity?.account_revision ?? p.account}
        p={p}
        onSettled={onSettled}
        onClose={onClose}
      />
    );
  if (step === "hosts") return <HostsDialog p={p} onSettled={onSettled} onClose={onClose} />;
  return <SetUpDialog p={p} onFound={onFound} onClose={onClose} />;
}
/** Steps the person takes in a dialog here. */
export const asksFor = (n: Next | null): n is Next =>
  n === "key" || n === "sign_in" || n === "set_up" || n === "model" || n === "hosts";

type Part = Omit<Props, "step" | "onSettled" | "onConnect">;

/** Only a web address is ever offered as a link, whatever the engine sends. */
const web = (url: string | null | undefined) => (url && /^https?:\/\//.test(url) ? url : undefined);
const Out = ({ to, children, main }: { to: string; children: string; main?: boolean }) => (
  <Button asChild kind={main ? "primary" : "plain"} className="self-start">
    <a href={to} target="_blank" rel="noreferrer">
      {children}
    </a>
  </Button>
);

export function KeyDialog({
  p,
  label = p.name,
  business,
  onSettled,
  onClose,
}: Omit<Props, "step" | "onFound" | "onConnect">) {
  // Do not submit a key typed for one account to a replacement shown by a live refresh.
  const identity = JSON.stringify([
    p.id,
    p.kind,
    p.name,
    p.account,
    p.connected,
    p.base_url,
    p.protocol,
    p.service,
    continuity(p)?.revision,
  ]);
  const [opened] = useState(identity);
  const stale = opened !== identity;
  const field = useRef<HTMLInputElement>(null);
  const [entered, setEntered] = useState(false);
  const [error, failed] = useState<EngineError>();
  const access = useProviderAccess(p, useMayConnectAI(), label);
  const pending = access.pending;
  const clear = () => {
    if (field.current) field.current.value = "";
    setEntered(false);
  };
  const setup = useAccountSetup();
  const [model, setModel] = useState(p.manual_model ?? "");
  const [address, setAddress] = useState(p.base_url ?? "");
  const talk = useAsk();
  const asking = useAsking()[p.id];
  const page = web(p.key_page);
  const own = p.kind === "local";
  const server = own && p.custom;
  const protocol = p.protocol ?? defaultProtocol;
  const moved = own && address.trim() !== (p.base_url ?? "");
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const key = field.current?.value.trim();
    if (stale || pending || (!own && !key)) return;
    // Never leave the key in query history or the field after submitting.
    clear();
    failed(undefined);
    try {
      const connected = await access.attempt(
        p,
        "connect",
        (warning) =>
          talk.connect({
            id: p.id,
            key: key || undefined,
            ...reviewedConnection(p),
            base_url: moved ? address.trim() : undefined,
            manual_model:
              setup && server && (moved || model.trim() !== (p.manual_model ?? ""))
                ? model.trim()
                : undefined,
            ...connectionAgreement(warning),
          }),
        field,
      );
      if (connected) onSettled(connected);
    } catch (e) {
      failed(asError(e));
    }
  };
  // Unmount the password field and any link to the old key page together.
  if (stale && !pending)
    return (
      <Dialog
        open
        title={t("Connect {name}", { name: label })}
        width="sm"
        onOpenChange={(open) => !open && onClose()}
        actions={<Button onClick={onClose}>{t("Close")}</Button>}
      >
        <p role="alert">{t("This connection changed. Close this window and open the account again.")}</p>
      </Dialog>
    );
  return (
    <>
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        title={t("Connect {name}", { name: label })}
        width="sm"
        actions={
          <>
            <Button onClick={onClose}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              type="submit"
              form="key"
              busy={pending}
              disabled={stale}
              why={!own && !entered && t("Paste the key first")}
            >
              {isModelServer(p)
                ? t("Connect and list models")
                : asking
                  ? t("Checking the connection to {name}", { name: p.name })
                  : t("Connect")}
            </Button>
          </>
        }
      >
        <form id="key" onSubmit={submit} className="flex flex-col gap-4">
          {business && p.custom && (
            <p className="text-sm wrap-anywhere">{t("Workspace: {name}", { name: business })}</p>
          )}
          {continuity(p) && (
            <div className="text-sm text-fg2">
              {savedAccount(p) && <p className="font-medium wrap-anywhere">{savedAccount(p)}</p>}
              <p>{impact(p, "login")}</p>
            </div>
          )}
          {server && (
            <div className="text-sm text-fg2">
              <p className="font-medium">{protocolLine(protocol)}</p>
              <p>{t("Add another connection to use a different protocol.")}</p>
            </div>
          )}
          <Field
            label={t("Key")}
            optional={own}
            error={error && `${engine(error.message)} ${engine(error.recovery ?? "")}`}
            hint={
              server
                ? `${keyFormat(protocol)} ${t("Kept encrypted where Chausar runs, and never shown again.")}`
                : t("Kept encrypted where Chausar runs, and never shown again.")
            }
          >
            <Input
              type="password"
              autoFocus
              autoComplete="off"
              spellCheck={false}
              ref={field}
              disabled={pending}
              onChange={(e) => setEntered(!!e.target.value.trim())}
            />
          </Field>
          {own && (
            <Field
              label={t("Address")}
              hint={
                server &&
                t("Enter the API root, including the version if required, such as {example}.", {
                  example: "https://example.com/v1",
                })
              }
              optional
            >
              <Input
                value={address}
                placeholder="http://127.0.0.1:11434/v1"
                disabled={pending}
                spellCheck={false}
                onChange={(e) => {
                  setAddress(e.target.value);
                  setModel("");
                  clear();
                }}
              />
            </Field>
          )}
          {setup && server && <ManualModel value={model} onChange={setModel} disabled={pending} />}
          {!p.custom && p.kind === "api" && (
            <p className="text-sm text-fg2">
              {t(
                "This key can be used across workspaces. Connecting sends a short test that may cost money.",
              )}
            </p>
          )}
          {p.custom && p.works_here != null && (
            <p className="text-sm text-mute">
              {t(
                "Changing the key or address limits this connection to this workspace again. One short test may cost money.",
              )}
            </p>
          )}
          {page && (
            <a
              href={page}
              target="_blank"
              rel="noreferrer"
              className="self-start underline underline-offset-3"
            >
              {t("Get a key from {name}", { name: p.name })}
            </a>
          )}
        </form>
      </Dialog>
      {access.dialog}
    </>
  );
}

/** Its own choice of model is not there for this account, so another one is asked and then kept. */
function ModelDialog({ p, onSettled, onClose }: Omit<Props, "step" | "onFound" | "onConnect">) {
  const [model, setModel] = useState<string>();
  const models = useModelList(p, model);
  const options = modelOptions(p, models);
  const selected = models.find((m) => m.id === model);
  const talk = useAsk();
  const { review } = useModelDefault();
  const ask = useMutation<Output<"providers.test">, EngineError, string>({
    mutationFn: async (m) => {
      const save = p.default && (await review(p));
      return talk.ask(p.id, m, save ? (answered) => save(answered, m) : undefined);
    },
    onSuccess: (r) => {
      if (r.ok) onSettled(r.provider);
    },
  });
  const wrong = ask.error?.message ?? (ask.data?.ok === false && ask.data.message);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !ask.isPending && onClose()}
      title={t("Choose a model")}
      about={p.reason && said(p.name, p.reason)}
      width="sm"
      actions={
        <>
          <Button disabled={ask.isPending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={ask.isPending}
            why={!selected && t("Choose a model first")}
            onClick={() => selected && ask.mutate(selected.id)}
          >
            {ask.isPending ? t("Asking it one short question") : t("Use it")}
          </Button>
        </>
      }
    >
      <div className="flex gap-2">
        <Field
          className="min-w-0 flex-1 wrap-anywhere"
          label={t("Model")}
          error={wrong || undefined}
          hint={selected && capabilities(selected)}
        >
          <Select
            value={selected && modelValue(selected.id)}
            disabled={ask.isPending || !options.length}
            onChange={(value) => {
              setModel(options.find((o) => o.value === value)?.id);
              ask.reset();
            }}
            options={options}
          />
        </Field>
        {!!options.length && <ArrangeModels p={p} />}
      </div>
      {!options.length && (
        <p role="status" className="text-sm text-fg2">
          {t("{name} does not list its models.", { name: p.name })}
        </p>
      )}
      <p className="mt-2 text-sm text-fg2">{t("Testing sends one short message and may cost money.")}</p>
    </Dialog>
  );
}

function SignInDialog({
  p,
  label = p.name,
  opener,
  ready,
  onFound,
  onConnect,
  onClose,
}: Part & {
  onConnect: () => void;
  ready: boolean;
}) {
  const server = useCurrentServer();
  // In a browser elsewhere, a page that returns to the engine's own computer would go nowhere.
  const here = /^(localhost|127\.|\[::1\])/.test(new URL(server.url).host);
  const way = here && p.id !== "antigravity" ? "browser" : "code";
  const call = useCall();
  const access = useProviderAccess(p, useMayConnectAI(), label);
  const [step, setStep] = useState<SignIn>();
  const [error, setError] = useState<EngineError>();
  const opening = useRef<Promise<SignIn> | null>(null);
  const [stopping, setStopping] = useState(false);
  const mounted = useRef(false);
  const cancel = useAction("providers.sign_in_cancel");
  const [renewing] = useState(() => {
    const saved = continuity(p);
    return saved?.expires_soon && saved.expires_at
      ? { at: saved.expires_at, revision: saved.account_revision, account: p.account }
      : undefined;
  });
  const changed =
    !!renewing &&
    (!p.connected || p.account !== renewing.account || p.continuity?.account_revision !== renewing.revision);
  // A connection that already worked when this dialog opened is not evidence of renewal.
  const renewed = (now: Provider) => {
    const review = continuity(now);
    return (
      !!renewing &&
      !changed &&
      now.account === renewing.account &&
      review?.account_revision === renewing.revision &&
      !!review?.expires_at &&
      now.state === "ready" &&
      review.expires_at > renewing.at
    );
  };
  const check = useAction("providers.detect", {
    quiet: true,
    onSuccess: (list) => {
      if (!mounted.current || stopping) return;
      const now = list.find((x) => x.id === p.id);
      if (now && (renewing ? renewed(now) : nextFor(now) !== "sign_in")) onFound(now);
    },
  });
  const begin = async () => {
    try {
      const result = await access.attempt(
        p,
        "sign_in",
        (warning, signal) => {
          setError(undefined);
          const review = warning ? { reviewed_access: warning } : {};
          opening.current = call(
            "providers.sign_in",
            { id: p.id, way, ...review, ...reviewedConnection(p) },
            signal,
          );
          return opening.current;
        },
        opener,
      );
      if (result) setStep(result);
      else if (mounted.current) onClose();
    } catch (e) {
      setError(asError(e));
    } finally {
      opening.current = null;
    }
  };
  const onOpen = useEffectEvent(begin);
  useEffect(() => {
    // Let the dialog mount before it starts. A discarded mount must not start a sign-in.
    const frame = new AbortController();
    mounted.current = true;
    queueMicrotask(() => {
      if (!frame.signal.aborted) void onOpen();
    });
    return () => {
      mounted.current = false;
      frame.abort();
    };
  }, []);
  const found = useEffectEvent(() => onFound(p));
  const waits = step?.step === "open_url" || step?.step === "code";
  const complete = renewing ? (waits || step?.step === "done") && renewed(p) : ready;
  useEffect(() => {
    if (!stopping && step && complete) found();
  }, [step, complete, stopping]);
  const close = async () => {
    if (stopping) return;
    if (waits || opening.current) {
      // The program learns which login to cancel only when start returns.
      // Keep this row pinned until cancellation finishes so a fast retry
      // cannot be cancelled by the previous dialog.
      setStopping(true);
      const result = await opening.current?.catch(() => undefined);
      if (waits || result?.step === "code" || result?.step === "open_url") {
        try {
          await cancel.mutateAsync({ id: p.id });
        } catch {
          // The action shows the error. Keep the page available for retry.
          setStopping(false);
          return;
        }
      }
    }
    if (mounted.current) onClose();
  };
  if (changed)
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        returnTo={opener}
        title={t("Sign in to {name}", { name: label })}
        actions={<Button onClick={onClose}>{t("Close")}</Button>}
        width="sm"
      >
        <p role="alert">{t("This connection changed. Close this window and open the account again.")}</p>
      </Dialog>
    );
  if (access.dialog) return access.dialog;
  if (stopping)
    return (
      <Dialog
        open
        onOpenChange={(open) => !open && void close()}
        title={t("Sign in to {name}", { name: label })}
        width="sm"
        returnTo={opener}
      >
        <p className="flex items-center gap-2 text-fg2" role="status">
          <Spinner /> {t("Stopping sign-in")}
        </p>
      </Dialog>
    );
  if (!access.pending && !step && !error) return null;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      returnTo={opener}
      title={t("Sign in to {name}", { name: label })}
      about={t("You sign in with its maker. Chausar never sees your password.")}
      width="sm"
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          {step?.step === "command" ? (
            // The command signed it in somewhere Chausar has to take over, which connecting does.
            <Button kind="primary" onClick={onConnect}>
              {t("Connect")}
            </Button>
          ) : (
            // Always there once it has begun: nobody should be held here by news that does not come.
            step && (
              <Button kind="primary" busy={check.isPending} onClick={() => check.mutate({ id: p.id })}>
                {check.error ? t("Try again") : t("I have signed in")}
              </Button>
            )
          )}
        </>
      }
    >
      {error ? (
        <ErrorNote
          error={error}
          onRetry={error.get("need") === "connection_review" ? undefined : () => void begin()}
        />
      ) : step ? (
        <Step step={step} name={p.name} />
      ) : (
        <Spinner label={t("Opening sign-in")} />
      )}
      {waits && (
        <p className="mt-3 text-sm text-fg2">
          {t("After sign-in, a short test may use your plan or cost money.")}
        </p>
      )}
      {check.isPending ? (
        <p role="status" className="mt-3 text-sm text-fg2">
          {t("Checking sign-in for {name}", { name: p.name })}
        </p>
      ) : check.error ? (
        <ErrorNote error={check.error} />
      ) : check.isSuccess ? (
        <p className="mt-3 text-sm text-fg2" role="status">
          {t("Sign-in isn’t confirmed yet. Finish in your browser or cancel and start again.")}
        </p>
      ) : (
        waits && (
          <p className="mt-5 flex items-center gap-2 text-fg2" role="status">
            <Spinner /> {t("Waiting for you to finish there")}
          </p>
        )
      )}
    </Dialog>
  );
}
function Step({ step, name }: { step: SignIn; name: string }) {
  if (step.step === "done") return <p>{t("You are signed in already.")}</p>;
  if (step.step === "command")
    return (
      <div className="flex flex-col gap-2">
        <p>{step.note ? said(name, step.note) : t("Run this in a terminal and follow it.")}</p>
        <Code value={step.command} className="[&_pre]:break-all [&_pre]:whitespace-pre-wrap" />
      </div>
    );
  const url = web(step.url);
  return (
    <div className="flex flex-col gap-3">
      {step.step === "code" && (
        <div>
          <p className="text-fg2">{t("Type this code on the page")}</p>
          <p className="mt-1 flex items-center gap-2 font-mono text-xl tracking-widest">
            {step.code}
            <CopyButton text={step.code} label={t("Copy the code")} />
          </p>
        </div>
      )}
      {url && (
        <Out to={url} main>
          {t("Open the sign-in page")}
        </Out>
      )}
    </div>
  );
}

/** A shut-in program asked for addresses it may not reach. Allowed only if they are its maker's. */
function HostsDialog({ p, onSettled, onClose }: Omit<Props, "step" | "onFound" | "onConnect">) {
  const talk = useAsk();
  const asked = p.fix?.hosts ?? [];
  const allow = useMutation<Provider, EngineError>({
    // The list replaces the one before, so the addresses allowed earlier go with it.
    mutationFn: () => talk.allow({ id: p.id, hosts: [...new Set([...(p.hosts ?? []), ...asked])] }),
    onSuccess: onSettled,
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Let {name} reach more addresses", { name: p.name })}
      about={t(
        "{name} tried to reach these and Chausar stopped it. Allow them only if they belong to {name}.",
        {
          name: p.name,
        },
      )}
      width="sm"
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={allow.isPending}
            why={!asked.length && t("Nothing to allow")}
            onClick={() => allow.mutate()}
          >
            {allow.isPending ? t("Updating allowed addresses") : t("Allow and test")}
          </Button>
        </>
      }
    >
      <ul className="flex flex-col gap-1 font-mono text-sm break-all" aria-label={t("Addresses")}>
        {asked.map((h) => (
          <li key={h}>{h}</li>
        ))}
      </ul>
      {allow.error && <ErrorNote error={allow.error} />}
    </Dialog>
  );
}

/** Something to do on the computer itself: install it, start it, or download a model. */
function SetUpDialog({ p, onFound, onClose }: Part) {
  const [still, setStill] = useState(false);
  const check = useAction("providers.detect", {
    onSuccess: (list) => {
      const now = list.find((x) => x.id === p.id);
      if (!now) return;
      if (now.state === p.state && now.fix?.kind === p.fix?.kind) setStill(true);
      else onFound(now);
    },
  });
  const page = web(p.fix?.url);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={p.id === "antigravity" ? t("Set up {name}", { name: p.name }) : (p.fix?.label ?? p.name)}
      about={p.reason && said(p.name, p.reason)}
      width="sm"
      actions={
        <>
          <Button onClick={onClose}>{t("Close")}</Button>
          <Button kind="primary" busy={check.isPending} onClick={() => check.mutate({ id: p.id })}>
            {t("Check again")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {p.fix?.command && (
          <>
            <p>{t("Run this in a terminal on the computer where Chausar runs.")}</p>
            <Code value={p.fix.command} className="[&_pre]:break-all [&_pre]:whitespace-pre-wrap" />
          </>
        )}
        {page && <Out to={page}>{t("Open its instructions")}</Out>}
        {still && !check.isPending && (
          <p role="status" className="text-fg2">
            {t("Not there yet. Finish the step above, then check again.")}
          </p>
        )}
      </div>
    </Dialog>
  );
}
