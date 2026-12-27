import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useCurrentServer, useEngine, useStatus } from "@/engine";
import { currentServer, servers, windowComputer } from "@/engine/servers";
import { t } from "@/i18n";
import { Button, Field, Input, confirm, toast } from "@/kit";
import { passkeyAttempt, type PasskeyCall, type Setup } from "./passkey-attempt";

type Shell = {
  core?: {
    invoke: (
      command: "desktop_account_passkey",
      args: { address: string; token: string; request: Parameters<PasskeyCall>[0] },
    ) => ReturnType<PasskeyCall>;
  };
};

function failure(reason: unknown, emailConfigured: boolean) {
  switch (reason) {
    case "browser":
      return t("Could not open your browser. Check your default browser and try again.");
    case "conflict":
      return t("Finish or cancel any open passkey request, then try again.");
    case "proof":
      return emailConfigured
        ? t("Sign in again with an email code, or use another passkey.")
        : t("Use another passkey, or set up email sign-in to get a code.");
    case "changed":
    case "expired":
      return t("This passkey request ended. Start again.");
    case "missing":
      return t("There is no passkey for this email account on this computer.");
    case "rejected":
      return t("The browser could not verify the passkey. Try again.");
    default:
      return t("Could not finish the passkey request. Try again.");
  }
}

type Props = {
  accountId?: string;
  expiresAt?: number;
  emailConfigured: boolean;
  busy: boolean;
  refresh: () => void;
};

export function AccountPasskeys(props: Props) {
  const server = useCurrentServer();
  const engine = useEngine();
  const status = useStatus();
  const { url, token } = server;
  const isCurrent = useCallback(() => {
    const local = window.__CHAUSAR__;
    const selected = currentServer(servers.get());
    return (
      status.state === "online" &&
      engine.getStatus() === status &&
      local?.platform === "desktop" &&
      local.url === url &&
      local.token === token &&
      selected?.url === url &&
      selected.token === token
    );
  }, [engine, status, url, token]);
  const invoke = (globalThis.window?.__TAURI__ as Shell | undefined)?.core?.invoke;
  if (!invoke || !isCurrent()) return null;
  return (
    <PasskeyWindow
      address={url}
      token={token}
      engine={engine}
      isCurrent={isCurrent}
      invoke={invoke}
      {...props}
    />
  );
}

function PasskeyWindow({
  address,
  token,
  engine,
  isCurrent,
  invoke,
  accountId,
  expiresAt,
  emailConfigured,
  busy,
  refresh,
}: Props & {
  address: string;
  token: string;
  engine: ReturnType<typeof useEngine>;
  isCurrent: () => boolean;
  invoke: NonNullable<Shell["core"]>["invoke"];
}) {
  const [setup, setSetup] = useState<Setup>();
  const [phase, setPhase] = useState<"opening" | "browser" | "cancelling">();
  const [error, setError] = useState<string>();
  const active = useRef<ReturnType<typeof passkeyAttempt> | undefined>(undefined);
  const generation = useRef(0);
  const revision = useRef(0);
  const request: PasskeyCall = useCallback(
    async (request) => {
      // Cancellation still needs to reach the original native attempt after a drop or switch.
      if (request.action !== "cancel" && !isCurrent()) throw "changed";
      return invoke("desktop_account_passkey", { address, token, request });
    },
    [address, invoke, isCurrent, token],
  );
  // A reconnect can be batched into one render without unmounting this window.
  const [view, setView] = useState({ request, accountId, expiresAt });
  if (view.request !== request || view.accountId !== accountId || view.expiresAt !== expiresAt) {
    setView({ request, accountId, expiresAt });
    setSetup(undefined);
    setPhase(undefined);
    setError(undefined);
  }
  const invalidate = useCallback(() => ++revision.current, []);
  const load = useCallback(async () => {
    const serial = invalidate();
    const reply = await request({ action: "setup" }).catch(() => undefined);
    if (serial === revision.current && isCurrent() && reply?.state === "setup") setSetup(reply.setup);
  }, [invalidate, isCurrent, request]);

  useEffect(() => {
    void load();
    const timer = setInterval(() => void load(), 60_000);
    return () => {
      clearInterval(timer);
      invalidate();
    };
  }, [accountId, expiresAt, invalidate, load]);

  useLayoutEffect(() => {
    const stop = () => {
      generation.current++;
      invalidate();
      active.current?.cancel();
      active.current = undefined;
    };
    const check = () => {
      if (isCurrent()) return;
      stop();
      setPhase(undefined);
      setError(undefined);
    };
    const offStatus = engine.onStatus(check);
    const offServers = servers.subscribe(check);
    const offComputer = windowComputer.subscribe(check);
    return () => {
      offStatus();
      offServers();
      offComputer();
      stop();
    };
  }, [accountId, expiresAt, engine, invalidate, isCurrent, request]);

  async function start(intent: Parameters<typeof passkeyAttempt>[1], at = generation.current) {
    const current = () => generation.current === at && isCurrent();
    if (!current() || active.current || busy) return;
    setError(undefined);
    setPhase("opening");
    const attempt = passkeyAttempt(
      request,
      intent,
      async () => current() && (await engine.checkConnection()) !== null && current(),
      () => {
        if (current()) setPhase("browser");
      },
    );
    active.current = attempt;
    try {
      const result = await attempt.result;
      if (!current() || active.current !== attempt) return;
      if (result.state === "complete") {
        if (result.mode === "enroll") toast(t("Passkey added"));
        if (result.mode === "remove") toast(t("Passkey removed"));
        refresh();
        await load();
      } else if (result.state !== "cancelled") {
        setError(failure(result.state, emailConfigured));
        refresh();
        await load();
      }
    } catch (reason) {
      if (current() && active.current === attempt) {
        setError(failure(reason, emailConfigured));
        refresh();
        await load();
      }
    } finally {
      if (active.current === attempt) {
        active.current = undefined;
        setPhase(undefined);
      }
    }
  }

  if (!phase && (!setup || setup.account_id !== (accountId ?? null) || (!accountId && !setup.can_sign_in))) {
    return null;
  }
  const login =
    setup?.account_id && setup.session ? { account_id: setup.account_id, session: setup.session } : undefined;
  return (
    <div className="space-y-3 border-t border-line pt-4">
      <h3 className="font-medium">{t("Passkeys on this computer")}</h3>
      {phase ? (
        <div className="space-y-2">
          <p role="status" className="text-fg2">
            {phase === "browser"
              ? t("Complete the passkey prompt in your browser, then return here.")
              : phase === "cancelling"
                ? t("Cancelling passkey request…")
                : t("Starting passkey request…")}
          </p>
          <Button
            disabled={phase === "cancelling"}
            onClick={() => {
              setPhase("cancelling");
              active.current?.cancel();
            }}
          >
            {t("Cancel")}
          </Button>
        </div>
      ) : login && setup ? (
        <>
          <p className="text-sm text-fg2">
            {t("Use passkeys to sign in to this account from Chausar on this computer.")}
          </p>
          {setup.keys.length > 0 && (
            <ul className="space-y-2">
              {setup.keys.map(({ id, label }, index) => (
                <li key={id} className="flex flex-wrap items-center justify-between gap-2">
                  <span className="min-w-0 break-words">{label}</span>
                  <Button
                    kind="danger"
                    aria-label={t("Remove passkey {number} ({name})", { number: index + 1, name: label })}
                    disabled={busy || (!setup.email_proof && setup.keys.length < 2)}
                    onClick={() => {
                      if (!isCurrent()) return;
                      const at = generation.current;
                      void confirm({
                        title: t("Remove this passkey?"),
                        about: t("This removes {name} from your account on this computer.", { name: label }),
                        action: t("Remove passkey"),
                        danger: true,
                      }).then((yes) => {
                        if (yes) void start({ mode: "remove", ...login, id }, at);
                      });
                    }}
                  >
                    {t("Remove passkey")}
                  </Button>
                </li>
              ))}
            </ul>
          )}
          <p className="text-sm text-fg2">
            {emailConfigured
              ? setup.email_proof
                ? t("If you lose a passkey, you can sign in with an email code.")
                : t(
                    "To add or remove a passkey using email, sign out, sign in with a new email code, then return here within five minutes.",
                  )
              : setup.keys.length > 0
                ? t("Set up email sign-in to recover access with an email code if you lose your passkeys.")
                : t("Set up email sign-in and sign in with a new code to add your first passkey.")}
          </p>
          {setup.keys.length >= setup.limit ? (
            <p className="text-sm text-fg2">{t("Remove a passkey before adding another.")}</p>
          ) : (
            (setup.email_proof || setup.keys.length > 0) && (
              <form
                className="space-y-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  const label = String(new FormData(event.currentTarget).get("label")).trim();
                  if (label) void start({ mode: "enroll", ...login, label });
                }}
              >
                <Field label={t("Passkey name")}>
                  <Input name="label" required maxLength={64} autoComplete="off" />
                </Field>
                <Button disabled={busy} type="submit">
                  {t("Add passkey")}
                </Button>
              </form>
            )
          )}
        </>
      ) : (
        <form
          className="space-y-2"
          onSubmit={(event) => {
            event.preventDefault();
            const email = String(new FormData(event.currentTarget).get("passkeyEmail")).trim();
            void start({ mode: "sign_in", email });
          }}
        >
          <Field label={t("Email address")}>
            <Input name="passkeyEmail" type="email" autoComplete="email" required maxLength={254} />
          </Field>
          <Button type="submit" disabled={busy}>
            {t("Sign in with a passkey")}
          </Button>
        </form>
      )}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}
