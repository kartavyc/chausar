import { useCallback, useEffect, useRef, useState } from "react";
import { useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input, confirm, toast } from "@/kit";
import { passkeyAttempt, type PasskeyCall, type Setup } from "./passkey-attempt";

type Shell = {
  core?: {
    invoke: (
      command: "desktop_account_passkey",
      args: { address: string; request: Parameters<PasskeyCall>[0] },
    ) => ReturnType<PasskeyCall>;
  };
};

function failure(reason: unknown) {
  switch (reason) {
    case "browser":
      return t("Could not open your browser. Check your default browser and try again.");
    case "conflict":
      return t("Finish or cancel any open passkey request, then try again.");
    case "proof":
      return t("Sign in again with an email code, or use another passkey.");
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
  busy: boolean;
  refresh: () => void;
};

export function AccountPasskeys(props: Props) {
  const server = useCurrentServer();
  const local = window.__CHAUSAR__;
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  if (!invoke || local?.platform !== "desktop" || server.url !== local.url || server.token !== local.token) {
    return null;
  }
  return <PasskeyWindow key={server.url} address={server.url} invoke={invoke} {...props} />;
}

function PasskeyWindow({
  address,
  invoke,
  accountId,
  expiresAt,
  busy,
  refresh,
}: Props & { address: string; invoke: NonNullable<Shell["core"]>["invoke"] }) {
  const [setup, setSetup] = useState<Setup>();
  const [phase, setPhase] = useState<"opening" | "browser" | "cancelling">();
  const [error, setError] = useState<string>();
  const active = useRef<ReturnType<typeof passkeyAttempt> | undefined>(undefined);
  const revision = useRef(0);
  const request: PasskeyCall = useCallback(
    (request) => invoke("desktop_account_passkey", { address, request }),
    [address, invoke],
  );
  const invalidate = useCallback(() => ++revision.current, []);
  const load = useCallback(async () => {
    const serial = invalidate();
    const reply = await request({ action: "setup" }).catch(() => undefined);
    if (serial === revision.current && reply?.state === "setup") setSetup(reply.setup);
  }, [invalidate, request]);

  useEffect(() => {
    void load();
    const timer = setInterval(() => void load(), 60_000);
    return () => {
      clearInterval(timer);
      invalidate();
    };
  }, [accountId, expiresAt, invalidate, load]);

  useEffect(
    () => () => {
      active.current?.cancel();
      active.current = undefined;
    },
    [request],
  );

  async function start(intent: Parameters<typeof passkeyAttempt>[1]) {
    if (active.current || busy) return;
    setError(undefined);
    setPhase("opening");
    const attempt = passkeyAttempt(request, intent, () => {
      if (active.current) setPhase("browser");
    });
    active.current = attempt;
    try {
      const result = await attempt.result;
      if (active.current !== attempt) return;
      if (result.state === "complete") {
        if (result.mode === "enroll") toast(t("Passkey added"));
        if (result.mode === "remove") toast(t("Passkey removed"));
        refresh();
        await load();
      } else if (result.state !== "cancelled") {
        setError(failure(result.state));
        refresh();
        await load();
      }
    } catch (reason) {
      if (active.current === attempt) {
        setError(failure(reason));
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
            {t(
              "Use passkeys to sign in to this account from Chausar on this computer. Email codes still work if you lose a passkey.",
            )}
          </p>
          {setup.keys.length > 0 && (
            <ul className="space-y-2">
              {setup.keys.map(({ id, label }) => (
                <li key={id} className="flex flex-wrap items-center justify-between gap-2">
                  <span className="min-w-0 break-words">{label}</span>
                  <Button
                    kind="danger"
                    disabled={busy || (!setup.email_proof && setup.keys.length < 2)}
                    onClick={() => {
                      void confirm({
                        title: t("Remove this passkey?"),
                        about: t("This removes {name} from your account on this computer.", { name: label }),
                        action: t("Remove passkey"),
                        danger: true,
                      }).then((yes) => {
                        if (yes) void start({ mode: "remove", ...login, id });
                      });
                    }}
                  >
                    {t("Remove passkey")}
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {!setup.email_proof && setup.keys.length < 2 && (
            <p className="text-sm text-fg2">
              {t(
                "To add or remove a passkey using email, sign out, sign in with a new email code, then return here within five minutes.",
              )}
            </p>
          )}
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
