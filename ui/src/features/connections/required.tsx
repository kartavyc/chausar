/** A running tool needs its direct account, even if the same app is already usable in chat. */
import type { ConnectorCard } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { AppMark } from "./app-mark";

export function requested(target: string) {
  const match = /^([a-z][a-z0-9_-]*)(?::(con_[a-zA-Z0-9_-]+))?$/.exec(target);
  return match ? { service: match[1]!, account: match[2] } : null;
}

export function available(c: ConnectorCard, account?: string) {
  return c.connections.filter((x) => !x.orphaned && (account ? x.id === account : !x.belongs_to));
}

export function RequiredConnection({
  target,
  chat,
}: {
  target: string;
  chat?: { pending: boolean; stopped: boolean; workspace: string };
}) {
  const owner = useOwner();
  const request = requested(target);
  const list = useOp("connectors.list", {}, { topics: ["connections"], enabled: !!owner && !!request });
  if (owner === false)
    return <p className="my-2 text-sm text-mute">{t("The workspace owner can connect this account.")}</p>;
  if (list.error) return <ErrorNote error={list.error} onRetry={() => void list.refetch()} />;
  if (!request) return null;
  if (!list.data) return <Waiting />;
  const c = list.data.connectors.find((x) => x.id === request.service);
  if (!c) return <p className="text-sm text-mute">{t("This connector no longer exists.")}</p>;
  const accounts = available(c, request.account);
  const ready = accounts.some((x) => x.state === "ready" && x.account);
  const missing = request.account && !accounts.length;
  // An account connected later says nothing about the task the owner stopped.
  const closed = chat && (chat.stopped || (!chat.pending && !ready));
  const incomplete = chat && accounts.some((x) => x.state === "signing_in");
  return (
    <div className="my-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-3">
      <AppMark id={c.id} />
      <div className="min-w-0 flex-1 basis-40">
        <p className="font-medium">{c.name}</p>
        <p className="text-sm text-fg2 [overflow-wrap:anywhere]">
          {closed
            ? t("This task is no longer waiting for a connection.")
            : missing
              ? t("This account is unavailable. Review the task before changing accounts.")
              : ready
                ? t("Direct account connected")
                : incomplete
                  ? t("Setup incomplete")
                  : request.account
                    ? t("Reconnect the same account to continue.")
                    : t("This task needs a direct connection.")}
        </p>
        {!ready && !missing && !closed && (
          <div className="mt-2 space-y-1 text-sm text-fg2 [overflow-wrap:anywhere]">
            {chat && (
              <p>{t("Connect {service} for {workspace}.", { service: c.name, workspace: chat.workspace })}</p>
            )}
            <p>{said(c.enables)}</p>
            {c.cost && <p>{said(c.cost)}</p>}
            {c.sign_in.some((k) => k === "api_key" || k === "password" || k === "bot_token") && (
              <p className="text-mute">
                {t("Enter private details only in the connection window. Keep them out of chat.")}
              </p>
            )}
          </div>
        )}
      </div>
      {!missing && !closed && (
        <Button
          size="sm"
          kind={ready ? "plain" : "primary"}
          onClick={() => openPanel("connector", "required/" + target)}
        >
          {ready
            ? t("Review account")
            : accounts.length
              ? t("Review sign-in")
              : t("Connect {name}", { name: c.name })}
        </Button>
      )}
    </div>
  );
}
