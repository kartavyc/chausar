import { type FormEvent, useEffect, useRef, useState } from "react";
import type { BillingConnection, BillingSnapshot } from "@/contracts";
import { asError, EngineError, useCall, useCurrentServer, useEvents, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Waiting, confirm } from "@/kit";
import { Details } from "./details";
import { Managed } from "./managed";
import { Link } from "@/shell/router";

export function Billing({ managed = false }: { managed?: boolean }) {
  const server = useCurrentServer();
  const status = useStatus();
  const [generation, bump] = useState(0);
  const refresh = () => bump((n) => n + 1);
  useEvents((event) => {
    if (event.topic === "billing") refresh();
  });
  return (
    <div className="space-y-5 break-words">
      {!managed && (
        <div>
          <h2 className="text-xl font-semibold tracking-tight narrow:hidden">{t("Plans and credits")}</h2>
          <p className="text-fg2">{server.name}</p>
        </div>
      )}
      {status.state === "online" ? (
        <Connection managed={managed} key={JSON.stringify([server.id, generation])} refresh={refresh} />
      ) : (
        <p role="status">{t("Reconnect to this server to check billing.")}</p>
      )}
    </div>
  );
}

type Refresh = { refresh: () => void; managed?: boolean };

// Never reuse an inactive query's account or balance on return to this screen.
function Connection({ refresh, managed }: Refresh) {
  const call = useCall();
  const [connection, setConnection] = useState<BillingConnection | null>();
  const [error, fail] = useState<EngineError>();
  const [pending, busy] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    void call("billing.connection", {}, controller.signal)
      .then((info) => {
        if (!controller.signal.aborted) setConnection(info);
      })
      .catch((e) => {
        if (!controller.signal.aborted) fail(asError(e));
      });
    return () => controller.abort();
  }, [call]);
  if (error) return <ErrorNote error={error} onRetry={refresh} />;
  if (connection === undefined) return <Waiting />;
  if (!connection && managed)
    return (
      <Link className="text-accent-text underline" to="/settings/billing">
        {t("Connect a billing provider in Plans and credits to see managed servers.")}
      </Link>
    );
  if (!connection) return <Connect refresh={refresh} />;
  const { origin, account, server, id } = connection;
  async function disconnect() {
    if (
      !(await confirm({
        title: t("Disconnect billing?"),
        about: t(
          "This removes the saved token for {account} on {server}. Your subscription and credits stay with the provider.",
          { account, server },
        ),
        action: t("Disconnect"),
      }))
    )
      return;
    busy(true);
    try {
      await call("billing.disconnect", { id });
      refresh();
    } catch (e) {
      fail(asError(e));
    }
  }
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <p className="font-medium">{origin}</p>
          <p className="text-fg2">{t("Account {account} · Server {server}", { account, server })}</p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={refresh} disabled={pending}>
            {t("Refresh")}
          </Button>
          {!managed && (
            <Button size="sm" onClick={() => void disconnect()} busy={pending}>
              {t("Disconnect")}
            </Button>
          )}
        </div>
      </div>
      {!pending && <Live managed={managed} connection={connection} refresh={refresh} />}
    </>
  );
}

function Connect({ refresh }: Refresh) {
  const call = useCall();
  const field = useRef<HTMLInputElement>(null);
  const [pending, busy] = useState(false);
  const [error, fail] = useState<EngineError>();
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || !field.current) return;
    const form = new FormData(event.currentTarget);
    const token = field.current.value.trim();
    field.current.value = "";
    busy(true);
    fail(undefined);
    try {
      await call("billing.connect", {
        origin: String(form.get("origin")).trim(),
        account: String(form.get("account")).trim(),
        server: String(form.get("server")).trim(),
        token,
      });
      refresh();
    } catch (e) {
      fail(asError(e));
      busy(false);
    }
  }
  return (
    <form className="space-y-4" onSubmit={(e) => void submit(e)}>
      <p>{t("Billing is optional. You can keep using Chausar without connecting it.")}</p>
      <p className="text-fg2">
        {t(
          "Use a provider that supports Chausar billing v1. This server will send your token to the address below to verify the account and check for updates while this page is open.",
        )}
      </p>
      <Field label={t("Billing provider address")} hint={t("Use the HTTPS address without a path.")}>
        <Input name="origin" type="url" autoComplete="off" required disabled={pending} />
      </Field>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("Billing account ID")}>
          <Input name="account" required disabled={pending} />
        </Field>
        <Field label={t("Provider server ID")}>
          <Input name="server" required disabled={pending} />
        </Field>
      </div>
      <Field
        label={t("Read-only billing token")}
        hint={t("Use only a token issued for this account and server. It will be saved in the vault.")}
      >
        <Input ref={field} type="password" required autoComplete="off" disabled={pending} />
      </Field>
      {error && <ErrorNote error={error} />}
      <Button type="submit" kind="primary" busy={pending}>
        {t("Verify and connect")}
      </Button>
    </form>
  );
}

function Live({ connection, refresh, managed }: Refresh & { connection: BillingConnection }) {
  const call = useCall();
  const [view, show] = useState<BillingSnapshot>();
  const [error, fail] = useState<EngineError>();
  useEffect(() => {
    if (error) return;
    let controller: AbortController | undefined;
    let next: ReturnType<typeof setTimeout>;
    let expiry: ReturnType<typeof setTimeout>;
    function stop() {
      controller?.abort();
      clearTimeout(next);
      clearTimeout(expiry);
    }
    async function read(after?: number) {
      const request = new AbortController();
      controller = request;
      try {
        const data = await call("billing.snapshot", { connection: connection.id, after }, request.signal);
        if (request.signal.aborted) return;
        if (
          data.account !== connection.account ||
          data.server !== connection.server ||
          data.remaining_ms == null ||
          !Number.isSafeInteger(data.remaining_ms) ||
          data.remaining_ms <= 0 ||
          data.remaining_ms > 60_000
        ) {
          throw new EngineError({ code: "conflict", message: t("Refresh to check the billing account.") });
        }
        clearTimeout(expiry);
        show(data);
        expiry = setTimeout(() => {
          stop();
          show(undefined);
          fail(new EngineError({ code: "timeout", message: t("Refresh to check the billing account.") }));
        }, data.remaining_ms);
        next = setTimeout(() => void read(data.live ? data.revision : undefined), data.live ? 1000 : 30_000);
      } catch (e) {
        if (request.signal.aborted) return;
        stop();
        show(undefined);
        fail(asError(e));
      }
    }
    function visibility() {
      stop();
      show(undefined);
      fail(undefined);
      if (!document.hidden) void read();
    }
    document.addEventListener("visibilitychange", visibility);
    visibility();
    return () => {
      stop();
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [call, connection, error]);
  if (error) return <ErrorNote error={error} onRetry={refresh} />;
  if (!view) return <Waiting />;
  if (managed)
    return (
      <Managed key={view.revision} connection={connection} view={view} refresh={refresh} onError={fail} />
    );
  return <Details key={view.revision} connection={connection} view={view} onError={fail} />;
}
