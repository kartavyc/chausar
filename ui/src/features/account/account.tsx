import { useState } from "react";
import { asError, type EngineError, type Input as OpInput, type Output, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Section, Waiting, confirm, full, useNow } from "@/kit";
import { CodeField, PersonCheck } from "./code-fields";
import { DeleteAccount } from "./delete-account";
import { checkPage } from "./check-page";
import { OrganizationSignIn } from "./organization-sign-in";
import { OwnerAccess } from "./owner-access";
import { AccountPasskeys } from "./passkeys";

type Pending = Output<"account.request_code"> & { email: string };

export function Account() {
  const status = useOp("account.status", {}, { every: 60_000, topics: ["account", "account_sessions"] });
  const call = useCall();
  const [pending, setPending] = useState<Pending>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const now = useNow();
  const account = status.data;
  const session = account?.session;
  const page = checkPage(account?.check_url);
  const configured = !!account?.check_url;
  const desktop = globalThis.window?.__CHAUSAR__?.platform === "desktop";
  // Older engines cannot guard a write against newer settings. Only offer setup
  // with the revision that came with this form.
  const revision =
    account?.can_configure &&
    "configuration_revision" in account &&
    typeof account.configuration_revision === "string"
      ? account.configuration_revision
      : undefined;

  // Keep credentials out of query keys, mutation caches and form drafts.
  async function run(action: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await action();
      await status.refetch();
    } catch (e) {
      const failure = asError(e);
      setError(failure);
      if (failure.code === "conflict") await status.refetch();
    } finally {
      setBusy(false);
    }
  }
  const signOut = () =>
    run(async () => {
      await call("account.sign_out", {});
      setPending(undefined);
    });
  const change = async (service?: NonNullable<OpInput<"account.configure">["service"]>) => {
    if (!revision) return;
    if (
      configured &&
      !(await confirm({
        title: t("End email sessions on all devices?"),
        about: t("This also cancels unused codes. Your workspaces and connected devices stay as they are."),
        action: service ? t("Save changes") : t("Turn off email sign-in"),
      }))
    )
      return;
    await run(async () => {
      const input = { disable: !service, service, expected_revision: revision };
      await call("account.configure", input);
      setPending(undefined);
    });
  };
  return (
    <Section title={t("Email account")}>
      <div className="mt-3 space-y-4">
        <p className="text-fg2">
          {t(
            "Email sign-in is optional. You can work offline without it. Signing in here gives no access to workspaces or owner controls.",
          )}
        </p>
        {status.error ? (
          <ErrorNote error={status.error} onRetry={() => void status.refetch()} />
        ) : !account ? (
          <Waiting />
        ) : session && now < session.expires_at ? (
          <div className="space-y-2">
            <p className="font-medium break-words">{t("Signed in as {email}", { email: session.email })}</p>
            <p className="text-sm text-fg2">
              {t("This session ends on {date}.", { date: full(session.expires_at) })}
            </p>
            <Button busy={busy} onClick={signOut}>
              {t("Sign out of email account")}
            </Button>
            <DeleteAccount
              key={JSON.stringify([session.account_id, session.expires_at])}
              session={session}
              page={page}
              busy={busy}
              run={run}
            />
          </div>
        ) : pending ? (
          <form
            className="space-y-3"
            key="code"
            onSubmit={(e) => {
              e.preventDefault();
              const code = String(new FormData(e.currentTarget).get("code")).trim();
              e.currentTarget.reset();
              void run(async () => {
                await call("account.verify", { email: pending.email, request_id: pending.request_id, code });
                setPending(undefined);
              });
            }}
          >
            {now >= pending.expires_at ? (
              <p role="status">{t("The code has expired. Start again for a new one.")}</p>
            ) : (
              <>
                <CodeField email={pending.email} />
                <Button kind="primary" type="submit" busy={busy}>
                  {t("Sign in")}
                </Button>
              </>
            )}
            <Button kind="ghost" disabled={busy} onClick={signOut}>
              {t("Start again")}
            </Button>
          </form>
        ) : page ? (
          <form
            key="request"
            className="space-y-3"
            onSubmit={(e) => {
              e.preventDefault();
              const form = new FormData(e.currentTarget);
              const email = String(form.get("email")).trim();
              const proof = String(form.get("proof")).trim();
              const input = e.currentTarget.elements.namedItem("proof");
              if (input instanceof HTMLInputElement) input.value = "";
              void run(async () => {
                const challenge = await call("account.request_code", { email, proof });
                setPending({ ...challenge, email });
              });
            }}
          >
            <Field
              label={t("Email address")}
              hint={t("Your first sign-in creates an account on this server.")}
            >
              <Input name="email" type="email" required maxLength={254} autoComplete="email" />
            </Field>
            <PersonCheck page={page} />
            <Button type="submit" kind="primary" busy={busy}>
              {t("Email me a code")}
            </Button>
          </form>
        ) : (
          <p>{t("Email sign-in needs setup on the computer running Chausar.")}</p>
        )}
        {error && <ErrorNote error={error} />}
        {desktop && account && !status.error && !pending && (!session || now >= session.expires_at) && (
          <OrganizationSignIn refresh={() => void status.refetch()} />
        )}
        {desktop && account?.can_configure && !status.error && !pending && (
          <AccountPasskeys
            accountId={session && now < session.expires_at ? session.account_id : undefined}
            expiresAt={session?.expires_at}
            emailConfigured={configured}
            busy={busy}
            refresh={() => void status.refetch()}
          />
        )}
        {revision && !status.error && (
          <details key={revision} open={!configured} className="border-t border-line pt-4">
            <summary className="cursor-pointer font-medium">{t("Email sign-in settings")}</summary>
            <form
              className="mt-3 space-y-3"
              onSubmit={(e) => {
                e.preventDefault();
                const data = new FormData(e.currentTarget);
                const get = (name: string) => String(data.get(name)).trim();
                e.currentTarget.reset();
                void change({
                  sender: get("sender"),
                  check_url: get("check_url"),
                  resend_key: get("resend_key"),
                  turnstile_secret: get("turnstile_secret"),
                });
              }}
            >
              <p className="text-sm text-fg2">
                {t(
                  "Host the supplied account-check.html on a separate HTTPS site with your public Turnstile site key. Use a verified Resend sender. Chausar stores both private keys in its vault.",
                )}
              </p>
              <Field label={t("Turnstile page address")}>
                <Input type="url" name="check_url" defaultValue={page?.href} required />
              </Field>
              <Field label={t("Turnstile secret key")}>
                <Input name="turnstile_secret" type="password" autoComplete="off" required />
              </Field>
              <Field label={t("Sender email address")}>
                <Input name="sender" type="email" required autoComplete="off" />
              </Field>
              <Field label={t("Resend API key")}>
                <Input name="resend_key" type="password" autoComplete="off" required />
              </Field>
              <div className="flex flex-wrap gap-2">
                <Button type="submit" busy={busy}>
                  {t("Save email settings")}
                </Button>
                {configured && (
                  <Button kind="danger" disabled={busy} onClick={() => void change()}>
                    {t("Turn off email sign-in")}
                  </Button>
                )}
              </div>
            </form>
          </details>
        )}
        {account?.can_configure && !status.error && !pending && <OwnerAccess />}
      </div>
    </Section>
  );
}
