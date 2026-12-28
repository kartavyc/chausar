import { useEffect, useRef, useState } from "react";
import type { WhatsAppChat, WhatsAppImported } from "@/contracts";
import { asError, useCall, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Select, full } from "@/kit";
import { go } from "@/shell/router";

function name(chat: string) {
  return chat.endsWith("@c.us")
    ? "+" + chat.split("@")[0]
    : t("WhatsApp ID {id}", { id: chat.split("@")[0]! });
}

type ChatList = { chats: WhatsAppChat[]; complete: boolean };
type ImportResult = WhatsAppImported & { complete?: boolean };

function chatList(result: ChatList | WhatsAppChat[]): ChatList {
  // Older engines reported only the first page and did not indicate whether it was complete.
  return Array.isArray(result) ? { chats: result, complete: false } : result;
}

export function WhatsAppChats({ id }: { id: string }) {
  const call = useCall();
  const workspace = useWorkspace();
  const [list, setList] = useState<ChatList>();
  const [chat, choose] = useState("");
  const [includeSent, setIncludeSent] = useState(false);
  const [busy, wait] = useState<"list" | "import">();
  const [problem, report] = useState<ReturnType<typeof asError>>();
  const [imported, showImport] = useState<ImportResult>();
  const active = useRef<AbortController>(null);
  useEffect(
    () => () => {
      active.current?.abort();
      active.current = null;
    },
    [],
  );
  async function run(selected?: string) {
    if (active.current) return;
    const action = new AbortController();
    active.current = action;
    wait(selected ? "import" : "list");
    setIncludeSent(false);
    report(undefined);
    showImport(undefined);
    try {
      if (!selected) {
        choose("");
        setList(undefined);
        setList(chatList(await call("connections.whatsapp_chats", { id }, action.signal)));
      } else {
        const input = { id, chat: selected, ...(includeSent && { include_sent: true }) };
        showImport(await call("connections.whatsapp_import", input, action.signal));
      }
    } catch (e) {
      if (!action.signal.aborted) report(asError(e));
    } finally {
      if (active.current === action) {
        active.current = null;
        wait(undefined);
      }
    }
  }
  return (
    <div className="min-w-0 space-y-3 pb-3 text-sm">
      <Button busy={busy === "list"} disabled={busy === "import"} size="sm" onClick={() => void run()}>
        {list ? t("Refresh chats") : t("Choose a direct chat")}
      </Button>
      {list && !list.complete && (
        <p role="status">{t("This chat list is incomplete. Older chats may be missing.")}</p>
      )}
      {list &&
        (list.chats.length === 0 ? (
          <p>{t("No direct chats found in this check.")}</p>
        ) : (
          <>
            <Select
              label={t("Direct chat")}
              value={chat || "pick"}
              disabled={!!busy}
              onChange={(value) => {
                choose(value === "pick" ? "" : value);
                setIncludeSent(false);
                showImport(undefined);
                report(undefined);
              }}
              options={[
                { value: "pick", label: t("Choose a direct chat") },
                ...list.chats.map((r) => ({ value: r.chat, label: name(r.chat) + " · " + full(r.last_at) })),
              ]}
            />
            <p className="text-fg2">
              {t(
                "Only incoming texts since linking are added by default. People and automations with Inbox access in {workspace} can read imported texts. Unlinking keeps them in Inbox.",
                { workspace: workspace.name },
              )}
            </p>
            {chat && (
              <Checkbox
                label={t(
                  "Also include texts sent from this WhatsApp account to {chat} since linking, just for this import.",
                  { chat: name(chat) },
                )}
                disabled={!!busy}
                checked={includeSent}
                onChange={setIncludeSent}
              />
            )}
            <Button
              size="sm"
              disabled={!chat || busy === "list"}
              busy={busy === "import"}
              onClick={() => void run(chat)}
            >
              {t("Add to Inbox")}
            </Button>
          </>
        ))}
      {problem && (
        <div role="alert" className="space-y-1 text-fail">
          <p>{said(problem.message)}</p>
          {chat && ["unavailable", "timeout", "conflict", "cancelled"].includes(problem.code) && (
            <p>{t("Try adding this chat again. Select sent texts again if you want to include them.")}</p>
          )}
        </div>
      )}
      {imported && (
        <div className="flex flex-wrap items-center gap-2">
          <span role="status">
            {imported.added === 0
              ? t("No messages added in this check.")
              : imported.added === 1
                ? t("Added one new message.")
                : t("Added {count} new messages.", { count: imported.added })}
            {imported.complete !== true && (
              <> {t("This chat history is incomplete. Older messages may be missing.")}</>
            )}
          </span>
          <Button size="sm" onClick={() => go("/inbox")}>
            {t("Open Inbox")}
          </Button>
        </div>
      )}
    </div>
  );
}
