import { useRef, useState } from "react";
import type { Connection, ConnectStep } from "@/contracts";
import { useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";

import { MailLookup, outsideDomain, ServerWarning, type Lookup } from "./mail-lookup";

type Form = Extract<ConnectStep, { step: "form" }>;
type Servers = { imap_host: string; imap_port: string; smtp_host: string; smtp_port: string };

function domain(address: string) {
  return /^[^@\s]+@[^@\s]+$/.test(address.trim()) ? address.trim().split("@")[1]?.toLowerCase() : undefined;
}

// Exact domains only. Never query DNS, send the address to a lookup service,
// or derive a password destination from an arbitrary domain.
export function mailPreset(address: string): Servers | undefined {
  const name = domain(address);
  if (!name) return;
  const servers = (incoming: string, outgoing: string, port = "465") => ({
    imap_host: incoming,
    imap_port: "993",
    smtp_host: outgoing,
    smtp_port: port,
  });
  if (["icloud.com", "me.com", "mac.com"].includes(name))
    return servers("imap.mail.me.com", "smtp.mail.me.com", "587");
  if (["yahoo.com", "ymail.com", "rocketmail.com"].includes(name))
    return servers("imap.mail.yahoo.com", "smtp.mail.yahoo.com");
  if (["gmail.com", "googlemail.com"].includes(name)) return servers("imap.gmail.com", "smtp.gmail.com");
  if (["fastmail.com", "aol.com", "zoho.com", "zoho.in", "zoho.eu"].includes(name))
    return servers("imap." + name, "smtp." + name);
  if (["gmx.com", "gmx.net"].includes(name)) return servers("imap." + name, "mail." + name, "587");
}

export function mailDefaults(account: Connection) {
  const config = account.config as Record<string, unknown> | null;
  const value = (key: string, fallback = "") => {
    const v = config?.[key];
    return typeof v === "string" || typeof v === "number" ? String(v) : fallback;
  };
  return {
    address: account.account?.email || value("address"),
    username: value("username"),
    imap_host: value("imap_host"),
    imap_port: value("imap_port", "993"),
    smtp_host: value("smtp_host"),
    smtp_port: value("smtp_port", "465"),
  };
}

export function MailFields({ form, busy, repair }: { form: Form; busy: boolean; repair: () => void }) {
  const ws = useWorkspace();
  const call = useCall();
  const supported = useHasAll(["connections.mail_autoconfig"]);
  const query = useOp("connections.get", { id: form.connection_id }, { topics: ["connections"] });
  const row = query.data;
  if (
    query.error ||
    (row &&
      (row.id !== form.connection_id ||
        row.workspace_id !== ws.id ||
        row.connector !== "mail" ||
        !["signing_in", "needs_attention", "expired"].includes(row.state)))
  )
    return (
      <p role="alert">
        {t("The connection changed. Close this window and check the account before trying again.")}
      </p>
    );
  if (!row) return <p role="status">{t("Loading mailbox settings…")}</p>;
  if (row.state !== "signing_in")
    return (
      <Button type="button" busy={busy} onClick={repair}>
        {t("Review mailbox settings")}
      </Button>
    );
  const review = row.removal_review;
  const lookup: Lookup | undefined =
    supported && review && !row.orphaned && (row.config as { plain?: boolean } | null)?.plain !== true
      ? (domain, signal) =>
          call("connections.mail_autoconfig", { connection_id: row.id, domain, review }, signal)
      : undefined;
  return (
    <MailForm
      key={JSON.stringify([ws.id, row.id, row.removal_review, row.updated_at, row.account, row.config])}
      account={row}
      busy={busy}
      lookup={lookup}
    />
  );
}

export function MailForm({ account, busy, lookup }: { account: Connection; busy: boolean; lookup?: Lookup }) {
  const [values, set] = useState(() => mailDefaults(account));
  const password = useRef<HTMLInputElement>(null);
  const preset = mailPreset(values.address);
  const name = domain(values.address);
  const outlook = ["outlook.com", "hotmail.com", "live.com", "msn.com"].includes(name ?? "");
  function change(patch: Partial<typeof values>) {
    if (password.current) password.current.value = "";
    set({ ...values, ...patch });
  }
  const host = (key: "imap_host" | "smtp_host", label: string) => (
    <Field label={label} className="min-w-0">
      <Input
        name={key}
        autoComplete="off"
        required
        value={values[key]}
        disabled={busy}
        onChange={(e) => change({ [key]: e.target.value })}
      />
    </Field>
  );
  const port = (key: "imap_port" | "smtp_port", label: string) => (
    <Field label={label}>
      <Input
        name={key}
        type="number"
        min={1}
        max={65535}
        required
        value={values[key]}
        disabled={busy}
        onChange={(e) => change({ [key]: e.target.value })}
      />
    </Field>
  );
  return (
    <>
      <Field label={t("Email address")}>
        <Input
          type="email"
          name="address"
          autoComplete="off"
          required
          value={values.address}
          readOnly={!!account.account}
          disabled={busy}
          onChange={(e) => {
            const address = e.target.value;
            const changed = domain(values.address) && domain(values.address) !== domain(address);
            change(
              changed
                ? { address, imap_host: "", smtp_host: "", imap_port: "993", smtp_port: "465", username: "" }
                : { address },
            );
          }}
        />
      </Field>
      {preset && (
        <Button type="button" size="sm" className="self-start" disabled={busy} onClick={() => change(preset)}>
          {t("Use suggested servers for {domain}", { domain: domain(values.address)! })}
        </Button>
      )}
      {lookup &&
        !busy &&
        !preset &&
        !outlook &&
        name &&
        /^[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z][a-z0-9-]*$/.test(name) && (
          <MailLookup
            key={JSON.stringify(values)}
            domain={name}
            lookup={lookup}
            apply={(found) =>
              change({
                imap_host: found.imap_host,
                imap_port: String(found.imap_port),
                smtp_host: found.smtp_host,
                smtp_port: String(found.smtp_port),
              })
            }
          />
        )}
      {outlook && (
        <p role="status" className="text-sm text-fg2">
          {t("Use the Outlook connection for Microsoft sign-in.")}
        </p>
      )}
      <div className="grid grid-cols-[minmax(0,1fr)_6.5rem] gap-2">
        {host("imap_host", t("IMAP server"))}
        {port("imap_port", t("IMAP port"))}
        {host("smtp_host", t("SMTP server"))}
        {port("smtp_port", t("SMTP port"))}
      </div>
      {!preset && name && outsideDomain(name, values.imap_host, values.smtp_host) && (
        <ServerWarning domain={name} />
      )}
      <p className="text-sm text-fg2">
        {t(
          "Confirm both servers with your provider. Setup checks incoming mail. Use Check IMAP and SMTP after connecting to test both without sending email.",
        )}
      </p>
      <Field label={t("User name")} hint={t("Usually your full email address.")}>
        <Input
          name="username"
          value={values.username}
          placeholder={values.address}
          autoComplete="off"
          required={!!mailDefaults(account).username}
          disabled={busy}
          onChange={(e) => change({ username: e.target.value })}
        />
      </Field>
      <Field
        label={t("App password")}
        hint={t("Create an app password in your mail account’s security settings.")}
      >
        <Input
          ref={password}
          type="password"
          name="password"
          required
          autoComplete="new-password"
          disabled={busy}
        />
      </Field>
      <Button kind="primary" type="submit" busy={busy}>
        {t("Connect")}
      </Button>
    </>
  );
}
