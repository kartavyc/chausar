import { ChatOrigin } from "./decision-chat";
import { Hand } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import type { ChatBrowserHandoff } from "@/engine/ops";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { Link, usePlace } from "@/shell/router";
import { HandoffReaction } from "./handoff-reaction";

const needs = [
  "browser.chat_handoffs",
  "browser.tab",
  "browser.take",
  "browser.hand_back",
  "browser.select_tab",
  "browser.watch",
  "browser.input",
] as const;

export function useBrowserHandoffs({
  chat,
  writes,
  beside,
  enabled = true,
}: {
  chat: string;
  writes: boolean;
  beside?: boolean;
  enabled?: boolean;
}) {
  const owner = useOwner();
  const supported = useHasAll(needs);
  const workspace = useWorkspace().id;
  const { path, query } = usePlace();
  const visible =
    enabled && !!owner && supported && (!!beside || path === "/chat/" + chat) && query.get("compact") !== "1";
  const requests = useOp(
    "browser.chat_handoffs",
    { conversation_id: chat },
    {
      enabled: visible,
      topics: [
        "browser_tabs",
        "browser_profiles",
        "devices",
        "workspaces",
        "agents",
        "conversations",
        "runs",
      ],
      every: 3000,
    },
  );
  const items =
    visible && !requests.error
      ? (requests.data ?? []).filter((item) => item.state === "asked" || item.state === "person")
      : [];
  const cards = visible && (
    <PendingHandoffs
      key={JSON.stringify([workspace, chat])}
      chat={chat}
      writes={writes && !beside}
      beside={beside}
      items={items}
      refetch={requests.refetch}
    />
  );
  return { items, cards };
}

type HandoffAction = "take" | "open" | "return";

function PendingHandoffs({
  chat,
  writes,
  beside,
  items,
  refetch,
}: {
  chat: string;
  writes: boolean;
  beside?: boolean;
  items: ChatBrowserHandoff[];
  refetch: () => Promise<unknown>;
}) {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  // A paired owner can see that help is needed, but only the host can
  // control a requested tab. Never open a panel or offer input remotely.
  const host = !me.error && me.data?.host_owner === true;
  const call = useCall();
  const { query } = usePlace();
  const panel = query.get("panel");
  const pending = useRef<AbortController | null>(null);
  const mayOpen = useRef(writes && host);
  const latest = useRef(items);
  const liveStatus = useRef<HTMLParagraphElement>(null);
  const [busy, setBusy] = useState<{ request: string; action: HandoffAction }>();
  const [notice, setNotice] = useState<{ text: string; error?: boolean }>();
  useLayoutEffect(() => {
    mayOpen.current = writes && host;
    latest.current = items;
  }, [writes, host, items]);
  useLayoutEffect(
    () => () => {
      pending.current?.abort();
      pending.current = null;
    },
    [call],
  );

  async function act(item: ChatBrowserHandoff, action: HandoffAction, trigger: HTMLButtonElement) {
    if (!host || !writes || !item.live || pending.current) return;
    const work = new AbortController();
    const address = window.location.pathname + window.location.search;
    pending.current = work;
    setBusy({ request: item.request, action });
    setNotice(undefined);
    const current = () =>
      !work.signal.aborted &&
      mayOpen.current &&
      address === window.location.pathname + window.location.search &&
      latest.current?.some(
        (x) =>
          x.request === item.request &&
          x.tab === item.tab &&
          x.live &&
          (x.state === "person" || (action === "take" && x.state === "asked")),
      );
    const input = { tab: item.tab, handoff: { conversation_id: chat, request: item.request } };
    try {
      if (action === "return") {
        await call("browser.hand_back", { ...input, clear_checkout: item.clear_checkout }, work.signal);
        if (!work.signal.aborted) {
          setNotice({ text: t("Handed back to the agent") });
          requestAnimationFrame(() => {
            if (document.activeElement === trigger || document.activeElement === document.body)
              liveStatus.current?.focus({ preventScroll: true });
          });
        }
      } else {
        if (action === "take") await call("browser.take", input, work.signal);
        if (!current()) return;
        await call("browser.select_tab", input, work.signal);
        if (current()) openPanel("browser-tab", item.tab);
      }
    } catch (error) {
      if (!work.signal.aborted) {
        const code = error && typeof error === "object" && "code" in error ? error.code : undefined;
        setNotice({
          text:
            code === "uncertain" || code === "timeout"
              ? t("The connection dropped. Check who has control before continuing.")
              : code === "not_allowed_now" || code === "not_found" || code === "conflict"
                ? t("This tab request changed or ended. Check the current request before continuing.")
                : t("The browser request could not be updated. Check its current state and try again."),
          error: true,
        });
      }
    } finally {
      // Do not unlock a stale Take or Hand back button while the new state loads.
      if (pending.current === work) await refetch();
      if (pending.current === work) {
        pending.current = null;
        setBusy(undefined);
      }
    }
  }

  if (!items.length && !notice) return null;
  return (
    <div className="mb-2 max-h-48 space-y-2 overflow-y-auto">
      {items.map((item, index) => (
        <BrowserHandoffCard
          key={item.request}
          item={item}
          chat={chat}
          host={host}
          number={items.length > 1 ? index + 1 : undefined}
          writes={writes}
          openChat={beside ? "/chat/" + encodeURIComponent(chat) : undefined}
          shown={panel === "browser-tab:" + item.tab}
          disabled={Boolean(busy && busy.request !== item.request)}
          busy={busy?.request === item.request ? busy.action : undefined}
          act={(action, trigger) => void act(item, action, trigger)}
        />
      ))}
      {notice && (
        <p
          ref={liveStatus}
          tabIndex={-1}
          role={notice.error ? "alert" : "status"}
          className="px-1 text-sm text-fg2"
        >
          {notice.text}
        </p>
      )}
    </div>
  );
}

function BrowserHandoffCard({
  item,
  chat,
  host,
  number,
  shown,
  writes,
  openChat,
  disabled,
  busy,
  act,
}: {
  item: ChatBrowserHandoff;
  chat: string;
  host: boolean;
  number?: number;
  shown: boolean;
  writes: boolean;
  openChat?: string;
  disabled: boolean;
  busy?: HandoffAction;
  act: (action: HandoffAction, trigger: HTMLButtonElement) => void;
}) {
  const heading = useId();
  const status = useId();
  const asked = item.state === "asked";
  return (
    <section
      data-chat-handoff={item.request}
      tabIndex={-1}
      aria-labelledby={heading}
      className="min-w-0 rounded-xl border border-line bg-surface p-3 text-sm wrap-anywhere"
    >
      <h3 id={heading} className="flex items-center gap-2 font-medium">
        <Hand size={15} className="shrink-0 text-accent-text" aria-hidden />
        {number ? t("Browser handoff {n}", { n: number }) : t("Browser handoff")}
      </h3>
      <ChatOrigin />
      <RequestOrigin chat={chat} item={item} />
      <p id={status} role="status" className="mt-1 text-fg2">
        {!item.live
          ? t("This tab is unavailable. Ask the agent to open it again.")
          : !host
            ? asked
              ? t(
                  "Open this chat on the computer running Chausar to take over. Keep private details out of chat.",
                )
              : t(
                  "You have control on the computer running Chausar. Hand back the tab there when you finish.",
                )
            : asked
              ? t("An agent needs your help in this tab. Keep private details out of chat.")
              : t(
                  "You have control. Closing the panel keeps it with you. Handing back gives the agent a blank tab.",
                )}
      </p>
      {item.live && host && openChat && (
        <Button asChild size="sm" className="mt-2">
          <Link to={openChat} aria-describedby={status}>
            {t("Open chat")}
          </Link>
        </Button>
      )}
      {item.live && host && !writes && !openChat && (
        <p className="mt-1 text-fg2">{t("Continue writing here to use the tab beside this chat.")}</p>
      )}
      {item.live && host && writes && (
        <div className="mt-2 flex flex-wrap gap-2 [&_button]:h-auto! [&_button]:min-h-8 [&_button]:max-w-full [&_button]:whitespace-normal!">
          {asked ? (
            <Button
              kind="primary"
              size="sm"
              aria-describedby={status}
              busy={busy === "take"}
              disabled={disabled || Boolean(busy && busy !== "take")}
              onClick={(event) => act("take", event.currentTarget)}
            >
              {t("Take over and open tab")}
            </Button>
          ) : (
            <>
              {!shown && (
                <Button
                  size="sm"
                  kind="primary"
                  aria-describedby={status}
                  busy={busy === "open"}
                  disabled={disabled || Boolean(busy && busy !== "open")}
                  onClick={(event) => act("open", event.currentTarget)}
                >
                  {t("Open tab")}
                </Button>
              )}
              <Button
                size="sm"
                aria-describedby={status}
                busy={busy === "return"}
                disabled={disabled || Boolean(busy && busy !== "return")}
                onClick={(event) => act("return", event.currentTarget)}
              >
                {item.clear_checkout ? t("Clear page and hand back") : t("Hand back")}
              </Button>
              <HandoffReaction
                key={JSON.stringify([item.tab, item.request, item.state, item.live, item.clear_checkout])}
                item={item}
                disabled={disabled || Boolean(busy)}
                onConfirm={(trigger) => act("return", trigger)}
              />
            </>
          )}
        </div>
      )}
    </section>
  );
}

// Resolve only the engine's binding for this request. The stable number
// distinguishes two private tabs without displaying a URL, title or reason.
function RequestOrigin({ chat, item }: { chat: string; item: ChatBrowserHandoff }) {
  const workspace = useWorkspace().id;
  const events = useOp("activity.list", { topics: ["browser_tabs"], entity_id: item.tab, limit: 30 });
  const agents = useOp("agents.list", {});
  if (events.error || agents.error) return null;
  const event = events.data?.find((e) => {
    const data = e.data as { conversation?: unknown; request?: unknown } | null;
    return (
      e.workspace_id === workspace &&
      e.topic === "browser_tabs" &&
      e.kind === "chat_handoff" &&
      e.entity_id === item.tab &&
      data?.conversation === chat &&
      data.request === item.request
    );
  });
  if (!event) return null;
  const id = (event.data as { agent?: unknown }).agent;
  const agent = agents.data?.find((a) => a.id === id && a.workspace_id === workspace && !a.hidden);
  return (
    <p className="mt-1 text-fg2">
      {agentName(agent, { always: true })} · {t("Private tab request {number}", { number: event.seq })}
    </p>
  );
}
