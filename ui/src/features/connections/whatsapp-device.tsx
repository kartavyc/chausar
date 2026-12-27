import { useEffect, useState } from "react";
import type { WhatsAppChat, WhatsAppPairing } from "@/contracts";
import { asError, useCall, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Select, Status, full } from "@/kit";
import { go } from "@/shell/router";
import { watchPairing } from "./whatsapp-pair";

type PairProps = { id: string; close: () => void };

export function PairPhone(props: PairProps) {
  if (useStatus().state !== "online")
    return <p role="alert">{t("Reconnect to Chausar to check the link.")}</p>;
  return <LivePair key={props.id} {...props} />;
}

function LivePair({ id, close }: PairProps) {
  const call = useCall();
  const [state, show] = useState<WhatsAppPairing | null>(null);
  const [problem, report] = useState("");
  const [checking, retry] = useState(0);
  const [cancelling, cancel] = useState(false);
  useEffect(() => {
    if (cancelling) return;
    return watchPairing(
      (signal) => call("connections.whatsapp_pair", { id }, signal),
      show,
      (e) => report(said(asError(e).message)),
    );
  }, [call, id, checking, cancelling]);
  if (state?.state === "linked")
    return (
      <div className="space-y-4">
        <Status tone="done">{t("Linked to {number}", { number: state.number })}</Status>
        <p>{t("Choose a direct chat in Connections to add messages to Inbox.")}</p>
        <Button kind="primary" onClick={close}>
          {t("Done")}
        </Button>
      </div>
    );
  if (state?.state === "expired")
    return (
      <div className="space-y-4">
        <Status tone="needs">{t("The QR code expired. Start again to get a new code.")}</Status>
        <Button onClick={close}>{t("Close")}</Button>
      </div>
    );
  const stop = async () => {
    cancel(true);
    show(null);
    try {
      await call("connections.remove", { id });
      close();
    } catch (error) {
      report(said(asError(error).message));
    }
  };
  return (
    <div className="space-y-4">
      <p>{t("In WhatsApp on your phone, open Linked devices, choose Link a device and scan the code.")}</p>
      {problem ? (
        <p role="alert" className="text-fail">
          {problem}
        </p>
      ) : state?.png && !cancelling ? (
        <>
          <img
            className="mx-auto w-72 max-w-full rounded-lg bg-white p-3"
            alt={t("WhatsApp pairing QR code")}
            draggable={false}
            src={"data:image/png;base64," + state.png}
          />
          <Status tone="working">{t("Waiting for your phone. Keep this code private.")}</Status>
        </>
      ) : (
        <Status tone="working">{t("Checking WhatsApp…")}</Status>
      )}
      <div className="flex gap-2">
        {cancelling && problem ? (
          <Button onClick={close}>{t("Close")}</Button>
        ) : (
          <>
            {problem && (
              <Button
                disabled={cancelling}
                onClick={() => {
                  report("");
                  retry(checking + 1);
                }}
              >
                {t("Try again")}
              </Button>
            )}
            <Button busy={cancelling} onClick={() => void stop()}>
              {t("Cancel setup")}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

function name(chat: string) {
  return chat.endsWith("@c.us")
    ? "+" + chat.split("@")[0]
    : t("WhatsApp ID {id}", { id: chat.split("@")[0]! });
}

export function WhatsAppChats({ id }: { id: string }) {
  const call = useCall();
  const workspace = useWorkspace();
  const [rows, set] = useState<WhatsAppChat[]>();
  const [chat, choose] = useState("");
  const [includeSent, setIncludeSent] = useState(false);
  const [busy, wait] = useState(false);
  const [note, report] = useState("");
  const [added, count] = useState<number>();
  async function run(selected?: string) {
    if (busy) return;
    wait(true);
    setIncludeSent(false);
    report("");
    count(undefined);
    try {
      if (!selected) {
        choose("");
        set(undefined);
        set(await call("connections.whatsapp_chats", { id }));
      } else {
        const input = { id, chat: selected, ...(includeSent && { include_sent: true }) };
        const result = await call("connections.whatsapp_import", input);
        count(result.added);
      }
    } catch (e) {
      report(said(asError(e).message));
    } finally {
      wait(false);
    }
  }
  return (
    <div className="min-w-0 space-y-3 pb-3 text-sm">
      <Button busy={busy} size="sm" onClick={() => void run()}>
        {rows ? t("Refresh chats") : t("Choose a direct chat")}
      </Button>
      {rows &&
        (rows.length === 0 ? (
          <p>{t("No incoming direct texts since linking.")}</p>
        ) : (
          <>
            <Select
              label={t("Direct chat")}
              value={chat || "pick"}
              disabled={busy}
              onChange={(value) => {
                choose(value === "pick" ? "" : value);
                setIncludeSent(false);
                count(undefined);
                report("");
              }}
              options={[
                { value: "pick", label: t("Choose a direct chat") },
                ...rows.map((r) => ({ value: r.chat, label: name(r.chat) + " · " + full(r.last_at) })),
              ]}
            />
            <p className="text-fg2">
              {t(
                "By default, only incoming texts since linking are added. Each check looks at up to 100 recent messages. People and automations with Inbox access in {workspace} can read imported texts. Unlinking keeps them in Inbox.",
                { workspace: workspace.name },
              )}
            </p>
            {chat && (
              <Checkbox
                label={t(
                  "Also include texts sent from this WhatsApp account to {chat} since linking, just for this import.",
                  { chat: name(chat) },
                )}
                disabled={busy}
                checked={includeSent}
                onChange={setIncludeSent}
              />
            )}
            <Button size="sm" disabled={!chat || busy} onClick={() => void run(chat)}>
              {t("Add to Inbox")}
            </Button>
          </>
        ))}
      {note && (
        <p role="alert" className="text-fail">
          {note}
        </p>
      )}
      {added !== undefined && (
        <div className="flex flex-wrap items-center gap-2">
          <span role="status">
            {added === 0
              ? t("No messages added in this check.")
              : added === 1
                ? t("Added one new message.")
                : t("Added {count} new messages.", { count: added })}
          </span>
          <Button size="sm" onClick={() => go("/inbox")}>
            {t("Open Inbox")}
          </Button>
        </div>
      )}
    </div>
  );
}
