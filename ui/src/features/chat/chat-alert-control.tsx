import { useQuery, useQueryClient } from "@tanstack/react-query";
import { AlarmClock, Bell, BellOff } from "lucide-react";
import { useRef, useState, type RefObject } from "react";
import type { ChatAlertPauseMode, Conversation } from "@/contracts";
import { opQuery, useAction, useCurrentServer, useEngine, useHasAll, useWorkspace } from "@/engine";
import { useMuted } from "@/features/home/notice-delivery";
import { locale, t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, Waiting, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { chatAlertState } from "./chat-alert-state";

const read = "conversations.alert_pause";
const write = "conversations.set_alert_pause";

function useAlertState(until?: number | null) {
  const snoozed = useMuted(until ?? 0);
  if (until === 0) return "muted";
  return snoozed ? chatAlertState(until) : "usual";
}

function statusLabel(state: ReturnType<typeof chatAlertState>) {
  if (state === "muted") return t("Chat alerts muted");
  if (state === "snoozed") return t("Chat alerts snoozed");
  return t("Chat alerts");
}

export function ChatAlertButton({ chat }: { chat: Conversation }) {
  const workspace = useWorkspace().id;
  const server = useCurrentServer();
  const supported = useHasAll([read, write]);
  if (
    !supported ||
    chat.workspace_id !== workspace ||
    chat.state === "archived" ||
    chat.channel_state === "archived" ||
    chat.origin === "history_import" ||
    chat.origin.startsWith("model-client:")
  )
    return null;
  return <ChatAlertControl key={JSON.stringify([server.id, workspace, chat.id])} chat={chat} />;
}

function ChatAlertControl({ chat }: { chat: Conversation }) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const can = useCan();
  const allowed = can(read) && can(write);
  const status = useAlertState(chat.alerts_paused_until);
  return (
    <>
      {allowed && (
        <IconButton
          ref={opener}
          size="sm"
          icon={status === "snoozed" ? AlarmClock : status === "muted" ? BellOff : Bell}
          className={status === "usual" ? undefined : "text-accent-text"}
          aria-haspopup="dialog"
          label={`${statusLabel(status)} · ${chat.title || t("New conversation")}`}
          onClick={() => setOpen(true)}
        />
      )}
      {open && (
        <AlertPauseDialog chat={chat} opener={opener} allowed={allowed} close={() => setOpen(false)} />
      )}
    </>
  );
}

function AlertPauseDialog({
  chat,
  opener,
  allowed,
  close,
}: {
  chat: Conversation;
  opener: RefObject<HTMLButtonElement | null>;
  allowed: boolean;
  close: () => void;
}) {
  const engine = useEngine();
  const client = useQueryClient();
  const workspace = useWorkspace().id;
  const query = useQuery({
    ...opQuery(engine, workspace, read, { id: chat.id }, ["devices", "workspaces", "privacy"]),
    enabled: allowed,
    refetchOnMount: "always",
  });
  const save = useAction(write, {
    quiet: true,
    onSuccess: (saved) => {
      const state = chatAlertState(saved.paused_until);
      void client.invalidateQueries({
        predicate: ({ queryKey: [op, ws] }) =>
          op === "follow-up-list" ||
          (ws === workspace &&
            (op === "conversations.list" ||
              op === "conversations.get" ||
              op === "notices.list" ||
              op === read)),
      });
      toast(state === "usual" ? t("Usual chat alerts resumed") : statusLabel(state));
      close();
    },
  });
  const current = query.isFetchedAfterMount && !query.error ? query.data : undefined;
  const state = useAlertState(current?.paused_until);
  const change = (mode: ChatAlertPauseMode) => {
    if (allowed && current && !query.isFetching && !save.isPending && !save.error)
      save.mutate({ id: chat.id, mode, revision: current.revision });
  };
  const reload = () => {
    save.reset();
    void query.refetch();
  };
  return (
    <Dialog
      open
      returnTo={opener}
      width="sm"
      title={t("Chat alerts")}
      about={chat.title || t("New conversation")}
      onOpenChange={(open) => !open && !save.isPending && close()}
    >
      <div className="space-y-4">
        <p className="text-sm text-fg2">
          {t(
            "Pause alerts for yourself in this chat. Your unread count stays visible. Owner approval alerts follow your usual settings.",
          )}
        </p>
        {!allowed ? (
          <p role="status">{t("Reconnect with access to this chat to check your alerts.")}</p>
        ) : query.error ? (
          <ErrorNote error={query.error} onRetry={reload} />
        ) : current ? (
          <>
            <p role="status" className="font-medium">
              {state === "usual"
                ? t("Following your usual alert settings")
                : state === "muted"
                  ? t("Muted until you resume")
                  : t("Snoozed until {time}", {
                      time: new Date(current.paused_until!).toLocaleString(locale(), {
                        dateStyle: "medium",
                        timeStyle: "short",
                      }),
                    })}
            </p>
            <fieldset
              disabled={save.isPending || query.isFetching || !!save.error}
              className="flex flex-wrap gap-2"
            >
              <Button size="sm" onClick={() => change("hour")}>
                {t("Snooze for 1 hour")}
              </Button>
              <Button size="sm" onClick={() => change("day")}>
                {t("Snooze for 24 hours")}
              </Button>
              {state !== "muted" && (
                <Button size="sm" onClick={() => change("mute")}>
                  {t("Mute until resumed")}
                </Button>
              )}
              {state !== "usual" && (
                <Button size="sm" kind="primary" onClick={() => change("resume")}>
                  {t("Resume chat alerts")}
                </Button>
              )}
            </fieldset>
            {save.isPending && (
              <p role="status" className="text-sm text-fg2">
                {t("Saving")}
              </p>
            )}
          </>
        ) : (
          <Waiting rows={2} />
        )}
        {allowed && !query.error && save.error && <ErrorNote error={save.error} onRetry={reload} />}
      </div>
    </Dialog>
  );
}
