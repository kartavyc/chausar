import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Field, Input, Select } from "@/kit";
import type { Config } from "./model";
import type { SetupProps } from "./setup";

const email = new Set(["gmail", "outlook", "mail"]);
const channels = new Set([...email, "telegram", "whatsapp", "slack", "discord"]);

/** Pick the actual connector that reports each message. A missing or changed
 * account is never silently replaced with the first account or with all. */
export function MessageStart({ config: c, set }: { config: Config; set: SetupProps["set"] }) {
  const q = useOp("connections.list", {}, { topics: ["connections"] });
  const channel = (c.channel as string) ?? "any";
  const exact = typeof c.sender === "string" ? c.sender.trim() : "";
  const needsEmail =
    !!exact && (channel === "any_email" || email.has(channel)) && !/^[^@\s]*@[^@\s]+$/.test(exact);
  const options = [
    { value: "any", label: t("Anywhere") },
    { value: "any_email", label: t("Any email account") },
    { value: "gmail", label: "Gmail" },
    { value: "outlook", label: "Outlook" },
    { value: "mail", label: t("Other email (IMAP)") },
    { value: "whatsapp", label: t("WhatsApp") },
    { value: "telegram", label: t("Telegram") },
    { value: "slack", label: t("Slack") },
    { value: "discord", label: "Discord" },
  ];
  if (!options.some((o) => o.value === channel))
    options.push({ value: channel, label: channel === "email" ? t("Email (older setting)") : channel });
  const mailbox = c.mailbox as { connection_id: string; account_id: string } | undefined;
  const accounts = (q.data ?? []).filter(
    (a) =>
      a.state === "ready" &&
      a.account?.id &&
      channels.has(a.connector) &&
      (channel === "any" || (channel === "any_email" ? email.has(a.connector) : channel === a.connector)),
  );
  const chosen = accounts.find(
    (a) => a.id === mailbox?.connection_id && a.account?.id === mailbox?.account_id,
  );
  const accountOptions = [
    { value: "any", label: t("All matching accounts") },
    ...accounts.map((a) => ({
      value: a.id,
      label: [a.account?.email || a.account?.handle || a.label, a.connector].join(" · "),
    })),
  ];
  if (mailbox && !chosen)
    accountOptions.push({
      value: "missing",
      label: q.isPending ? t("Checking accounts") : t("Account unavailable"),
    });
  return (
    <>
      <p className="text-sm text-mute">
        {t(
          "Only matching messages start this work. Automatic replies, delivery reports and contacts who opted out are skipped.",
        )}
      </p>
      <Field label={t("Where it comes in")} optional>
        <Select
          label={t("Where it comes in")}
          value={channel}
          onChange={(v) => set({ channel: v === "any" ? undefined : v })}
          options={options}
        />
      </Field>
      {channel === "email" && (
        <p role="status" className="text-sm text-fg2">
          {t(
            "This older rule misses Gmail, Outlook and other mailboxes. Choose an email option above and publish the change to include them.",
          )}
        </p>
      )}
      <Field label={t("Receiving account")} optional>
        <Select
          label={t("Receiving account")}
          options={accountOptions}
          value={chosen?.id ?? (mailbox ? "missing" : "any")}
          onChange={(v) => {
            if (v === "missing") return;
            const pick = accounts.find((a) => a.id === v);
            if (v === "any") set({ mailbox: undefined });
            else if (pick?.account?.id)
              set({ mailbox: { connection_id: pick.id, account_id: pick.account.id } });
          }}
        />
      </Field>
      {mailbox && !chosen && !q.isPending && (
        <p className="text-sm text-fail" role="alert">
          {t("This account cannot receive matching messages. Reconnect it or choose a matching account.")}
        </p>
      )}
      <Field
        label={t("Exact sender or domain")}
        optional
        hint={t("Use a full email, phone number or chat ID. For one email domain, enter @example.com.")}
      >
        <Input
          value={(c.sender as string) ?? ""}
          onChange={(e) => set({ sender: e.target.value || undefined }, "sender")}
        />
      </Field>
      {needsEmail && (
        <p role="status" className="text-sm text-fail">
          {t("To match email, use a full address or @domain, or clear the exact sender.")}
        </p>
      )}
      <Field label={t("Sender contains")} optional hint={t("Matches part of an address or chat ID.")}>
        <Input
          value={(c.from as string) ?? ""}
          onChange={(e) => set({ from: e.target.value || undefined }, "from")}
        />
      </Field>
      <Field label={t("Subject contains")} optional>
        <Input
          value={(c.subject as string) ?? ""}
          onChange={(e) => set({ subject: e.target.value || undefined }, "subject")}
        />
      </Field>
      <Field label={t("Has the words")} optional hint={t("Looks in the subject and message.")}>
        <Input
          value={(c.contains as string) ?? ""}
          onChange={(e) => set({ contains: e.target.value || undefined }, "contains")}
        />
      </Field>
      <Field label={t("Incoming files")} optional>
        <Select
          label={t("Incoming files")}
          value={c.has_files === true ? "yes" : c.has_files === false ? "no" : "any"}
          options={[
            { value: "any", label: t("With or without files") },
            { value: "yes", label: t("Only with files") },
            { value: "no", label: t("Only without files") },
          ]}
          onChange={(v) => set({ has_files: v === "any" ? undefined : v === "yes" })}
        />
      </Field>
    </>
  );
}
