import { type RefObject, useLayoutEffect } from "react";
import type { Conversation } from "@/contracts";
import {
  type Engine,
  useCurrentServer,
  useEngine,
  useHasAll,
  useStatus,
  useWorkspace,
  workspaceHere,
} from "@/engine";
import { currentServer, servers } from "@/engine/servers";
import { canLeaveChat } from "@/features/chat/agent-window";
import { t } from "@/i18n";
import { store, useStore } from "@/kit/store";
import { toast } from "@/kit/toast";
import {
  type RecentAgent,
  canAskFromTray,
  readerKey,
  recentAgentOps,
  recentAgents,
  recentChat,
  verifyRecentAgent,
} from "./recent-agents";
import { go, usePlace } from "./router";

const refreshEvery = 9_000;
const readTimeout = 7_000;
let revision = 0;

type Item = RecentAgent & { key: string };
type Reading = { scope: number; reader: string; items: Item[] };
type Report = { scope: number; revision: number; entries: { key: string; name: string }[] | null };
type Bridge = {
  core?: {
    invoke: {
      (command: "tray_recent_scope"): Promise<number | null>;
      (command: "tray_recent_report", args: { report: Report }): Promise<void>;
    };
  };
  webview?: { getCurrentWebview(): { label: string } };
  event?: {
    listen(
      event: "tray-recent-agent",
      receive: (event: { payload: unknown }) => void,
      options: { target: string },
    ): Promise<() => void>;
  };
};

type Focus = { engine: Engine; workspace: string; item: Item };
const focus = store<{ request?: Focus }>(null, {});
const chatPath = (id: string) => "/chat/" + id;
const address = () => window.location.pathname + window.location.search;
const blocked = () =>
  document.querySelector(
    '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"], [data-chat-recording], [data-draft-busy]',
  );

export function useDesktopRecentAgents(shared: boolean) {
  const engine = useEngine();
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const status = useStatus();
  const supported = useHasAll(recentAgentOps);
  const { path } = usePlace();
  useLayoutEffect(() => {
    const request = focus.get().request;
    if (request && path !== chatPath(request.item.chat)) focus.set({});
  }, [path]);

  useLayoutEffect(() => {
    if (shared || !supported || status.state !== "online" || workspace.state !== "active") return;
    const api = window.__TAURI__ as Bridge | undefined;
    const label = api?.webview?.getCurrentWebview().label;
    if (!api?.core || !api.event || !label || !/^main(-\d+)?$/.test(label)) return;
    const invoke = api.core.invoke;
    const ws = workspace.id;
    let closed = false;
    let reading = false;
    let scope: number | undefined;
    let snapshot: Reading | undefined;
    let poll: AbortController | undefined;
    let opening: AbortController | undefined;
    const current = () => {
      const active = currentServer(servers.get());
      return (
        !closed &&
        engine.getStatus() === status &&
        active?.url === server.url &&
        active.token === server.token &&
        workspaceHere(server.id) === ws
      );
    };
    const publish = (lease: number, entries: Report["entries"]) =>
      invoke("tray_recent_report", { report: { scope: lease, revision: ++revision, entries } }).catch(
        () => undefined,
      );
    const refresh = async () => {
      if (closed || reading) return;
      reading = true;
      const controller = new AbortController();
      poll = controller;
      const { signal } = controller;
      const timeout = window.setTimeout(() => controller.abort(), readTimeout);
      try {
        const lease = await invoke("tray_recent_scope");
        if (closed) return;
        scope = lease ?? undefined;
        if (lease == null) {
          snapshot = undefined;
          return;
        }
        if (!current() || signal.aborted) throw new Error();
        const opts = { workspace: ws, signal };
        const [me, spaces] = await Promise.all([
          engine.call("people.me", {}, opts),
          engine.call("workspaces.list", {}, { signal }),
        ]);
        if (!canAskFromTray(me, ws) || !spaces.some((space) => space.id === ws && space.state === "active"))
          throw new Error();
        const [agents, chats] = await Promise.all([
          engine.call("agents.list", {}, opts),
          engine.call("conversations.list", { limit: 48, history: { order: "recent" } }, opts),
        ]);
        if (!current() || signal.aborted) throw new Error();
        const reader = readerKey(me);
        const previous = snapshot?.scope === lease && snapshot.reader === reader ? snapshot.items : [];
        const items = recentAgents(me, ws, agents, chats).map((item) => ({
          ...item,
          key:
            previous.find(
              (old) => old.agent === item.agent && old.chat === item.chat && old.name === item.name,
            )?.key ?? crypto.randomUUID().replaceAll("-", ""),
        }));
        snapshot = { scope: lease, reader, items };
        await publish(
          lease,
          items.map(({ key, name }) => ({ key, name })),
        );
      } catch {
        snapshot = undefined;
        if (!closed && scope !== undefined) await publish(scope, null);
      } finally {
        clearTimeout(timeout);
        reading = false;
      }
    };

    const open = async ({ payload }: { payload: unknown }) => {
      const selection = snapshot;
      const item = selection?.items.find((row) => row.key === payload);
      if (!current() || !selection || !item || !canLeaveChat(false)) return;
      opening?.abort();
      const controller = new AbortController();
      opening = controller;
      const { signal } = controller;
      const timeout = window.setTimeout(() => controller.abort(), readTimeout);
      const before = address();
      const stillHere = () => current() && !signal.aborted && address() === before && !blocked();
      try {
        if ((await invoke("tray_recent_scope")) !== selection.scope || !stillHere()) return;
        const allowed = await verifyRecentAgent(engine, ws, selection.reader, item, signal);
        if ((await invoke("tray_recent_scope")) !== selection.scope || !stillHere() || !document.hasFocus())
          return;
        if (
          !allowed ||
          snapshot?.reader !== selection.reader ||
          !snapshot.items.some((r) => r.key === item.key)
        )
          throw new Error();
        go(chatPath(item.chat));
        const request = { engine, workspace: ws, item };
        focus.set({ request });
        window.setTimeout(() => {
          if (focus.get().request === request) focus.set({});
        }, readTimeout);
      } catch {
        if (stillHere()) {
          toast(t("This chat is unavailable here. Check the active workspace."));
          void refresh();
        }
      } finally {
        clearTimeout(timeout);
      }
    };

    const stop = api.event.listen("tray-recent-agent", (event) => void open(event), { target: label });
    const cancel = () => {
      opening?.abort();
      if (focus.get().request?.engine === engine) focus.set({});
    };
    // A click or keystroke while the engine checks access belongs to the person.
    window.addEventListener("pointerdown", cancel, true);
    window.addEventListener("keydown", cancel, true);
    window.addEventListener("popstate", cancel);
    window.addEventListener("focus", refresh);
    const timer = window.setInterval(refresh, refreshEvery);
    void stop.then(() => refresh()).catch(() => undefined);
    return () => {
      closed = true;
      cancel();
      poll?.abort();
      if (scope !== undefined) void publish(scope, null);
      clearInterval(timer);
      window.removeEventListener("focus", refresh);
      window.removeEventListener("pointerdown", cancel, true);
      window.removeEventListener("keydown", cancel, true);
      window.removeEventListener("popstate", cancel);
      void stop.then((off) => off()).catch(() => undefined);
    };
  }, [engine, server, shared, status, supported, workspace.id, workspace.state]);
}

export function useRecentAgentFocus(
  chat: Conversation,
  composer: RefObject<{ focus(): void } | null>,
  ready: boolean,
) {
  const engine = useEngine();
  const workspace = useWorkspace();
  const request = useStore(focus, (value) => value.request);
  useLayoutEffect(() => {
    if (
      !ready ||
      !request ||
      request.engine !== engine ||
      request.workspace !== workspace.id ||
      request.item.chat !== chat.id ||
      request.item.agent !== chat.agent_ids[0] ||
      !recentChat(chat, workspace.id)
    )
      return;
    const take = () => {
      const active = currentServer(servers.get());
      if (
        focus.get().request !== request ||
        active?.url !== engine.link.url ||
        active.token !== engine.link.token ||
        workspaceHere(active.id) !== workspace.id ||
        engine.getStatus().state !== "online" ||
        window.location.pathname !== chatPath(chat.id) ||
        !document.hasFocus() ||
        !composer.current ||
        blocked()
      )
        return;
      focus.set({});
      composer.current.focus();
    };
    // The native focus event and the chat query can arrive in either order.
    take();
    window.addEventListener("focus", take);
    return () => window.removeEventListener("focus", take);
  }, [chat, composer, engine, ready, request, workspace.id]);
}
