import type { Connection, Mailbox } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input, Select } from "@/kit";
import { BotAddress } from "./bot-address";
import type { Config, Def } from "./model";
import type { SetupProps } from "./setup";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

const email = new Set(["gmail", "outlook", "mail"]);
const channels = new Set([...email, "telegram", "whatsapp", "slack", "discord"]);

/** Pick the actual connector that reports each message. A missing or changed
 * account is never silently replaced with the first account or with all. */
export function MessageStart({
  config: c,
  set,
  def,
  node,
}: {
  config: Config;
  set: SetupProps["set"];
  def: Def;
  node: string;
}) {
  const q = useOp("connections.list", {}, { topics: ["connections"] });
  const channel = (c.channel as string) ?? "any";
  const exact = typeof c.sender === "string" ? c.sender.trim() : "";
  const botMail = c.bot_address !== undefined;
  const emailSender = /^[^@\s]*@[^@\s]+$/.test(exact);
  const needsEmail = !botMail && !!exact && (channel === "any_email" || email.has(channel)) && !emailSender;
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
  const mailbox = c.mailbox as Mailbox | undefined;
  const accounts = (q.data ?? []).filter(
    (a) =>
      a.state === "ready" &&
      !a.orphaned &&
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
      {c.folder_id !== undefined || (chosen && email.has(chosen.connector)) ? (
        <FolderChoice
          key={JSON.stringify([chosen?.id, chosen?.account?.id])}
          account={chosen && email.has(chosen.connector) ? chosen : undefined}
          folder={c.folder_id}
          set={set}
        />
      ) : !chosen && (channel === "any" || channel === "any_email" || email.has(channel)) ? (
        <p className="text-sm text-mute">
          {t("Choose one email account to filter by folder or Gmail label.")}
        </p>
      ) : null}
      <BotAddress
        mailbox={chosen && email.has(chosen.connector) ? mailbox : undefined}
        value={c.bot_address}
        def={def}
        node={node}
        set={set}
      />
      <Field
        label={t("Exact sender or domain")}
        optional={!botMail}
        hint={
          botMail
            ? t("Use a full email address or @example.com. The mailbox must verify the sender.")
            : t("Use a full email, phone number or chat ID. For one email domain, enter @example.com.")
        }
        error={
          botMail && !/^[^@\s]*@[^@\s.]+(?:\.[^@\s.]+)+$/.test(exact)
            ? t("Enter an email address or @example.com for the sender.")
            : undefined
        }
      >
        <Input
          value={(c.sender as string) ?? ""}
          aria-required={botMail || undefined}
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

type Labels = { account_id: string; labels: { id: string; name: string; type: string }[] };

function FolderChoice({
  account,
  folder,
  set,
}: {
  account?: Connection;
  folder: unknown;
  set: SetupProps["set"];
}) {
  const gmail = account?.connector === "gmail";
  const outlook = account?.connector === "outlook";
  const imap = account?.connector === "mail";
  const owner = useOwner();
  const canChoose = useHas(imap ? "connections.mail_choose_folder" : "connections.outlook_choose_folder");
  const watched = useOp(
    imap ? "connections.mail_folder_status" : "connections.outlook_folder_status",
    { connection_id: account?.id ?? "", account_id: account?.account?.id ?? "" },
    { enabled: outlook || imap },
  );
  const load = useAction("tools.call");
  const result = load.data as Labels | undefined;
  const labels = result && result.account_id === account?.account?.id ? result.labels : undefined;
  const options = [{ value: "any", label: t("No folder filter") }];
  if (account) {
    const inbox = account.connector === "outlook" ? "inbox" : "INBOX";
    options.push({ value: "id:" + inbox, label: t("Inbox") });
    for (const entry of watched.data ?? []) {
      options.push({ value: "id:" + entry.id, label: entry.path.join(" / ") || entry.name });
    }
    for (const entry of labels ?? []) {
      if (entry.type === "user" && entry.id !== inbox)
        options.push({ value: "id:" + entry.id, label: entry.name });
    }
  }
  const current = typeof folder === "string" && folder ? "id:" + folder : "missing";
  const known = options.some((o) => o.value === current);
  const loadingFolders = (outlook || imap) && canChoose && watched.isPending && !!folder;
  const unavailable = folder !== undefined && !known && !loadingFolders && (!gmail || !!result || !folder);
  if (!known && folder !== undefined)
    options.push({
      value: "missing",
      label:
        typeof folder === "string" && folder
          ? t("Folder or label {id}", { id: folder })
          : t("Choose a folder or label"),
    });
  return (
    <>
      <Field
        label={t("Folder or label")}
        optional
        hint={
          !account
            ? t("Choose one email account to filter by folder or Gmail label.")
            : gmail
              ? t("Only new Inbox mail with the selected label starts this workflow.")
              : (outlook || imap) && canChoose
                ? t("Choose Inbox or a folder the owner has selected for sync.")
                : t("This account checks only Inbox for new mail.")
        }
      >
        <Select
          label={t("Folder or label")}
          options={options}
          value={folder === undefined ? "any" : known ? current : "missing"}
          onChange={(v) => {
            if (v !== "missing") set({ folder_id: v === "any" ? undefined : v.slice(3) });
          }}
        />
      </Field>
      {gmail && account && (
        <Button
          size="sm"
          busy={load.isPending}
          onClick={() =>
            load.mutate({
              name: "gmail.labels",
              input: { connection_id: account.id, account_id: account.account?.id },
            })
          }
        >
          {t("Load Gmail labels")}
        </Button>
      )}
      {(outlook || imap) && canChoose && owner && (
        <Button size="sm" onClick={() => openPanel("connector", imap ? "mail" : "outlook")}>
          {t("Manage folder sync")}
        </Button>
      )}
      {unavailable && (
        <p role="alert" className="text-sm text-fail">
          {t("This folder or label is unavailable. Choose another or remove the filter.")}
        </p>
      )}
    </>
  );
}
