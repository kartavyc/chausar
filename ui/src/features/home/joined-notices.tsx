import { useLayoutEffect } from "react";
import { useCurrentServer, useEngine, useHas, useStatus, useWorkspace, workspaceHere } from "@/engine";
import { onNetworkChange } from "@/engine/network";
import { currentServer, servers, windowComputer } from "@/engine/servers";
import { t } from "@/i18n";
import { toast } from "@/kit";
import { go } from "@/shell/router";
import { DesktopNoticeClicks } from "./notice-open";
import { joinedClick, joinedDestination, joinedSnapshot } from "./joined-notice-access";

type Desktop = NonNullable<Window["__TAURI__"]> & {
  core?: { invoke: (command: string, data?: Record<string, unknown>) => Promise<unknown> };
  window?: { getCurrentWindow?: () => { label: string } };
};

const EVERY = 15_000;
const HANDOFF_TOPICS = new Set(["agents", "browser_tabs", "conversations", "devices", "workspaces"]);
const TOPICS = new Set([
  "agents",
  "browser_tabs",
  "routines",
  "approvals",
  "conversations",
  "devices",
  "insights",
  "messages",
  "runs",
  "sites",
  "tasks",
  "workspaces",
]);

export function JoinedNotices() {
  const engine = useEngine();
  const server = useCurrentServer();
  const { id, created_at, language } = useWorkspace();
  const online = useStatus().state === "online";
  const supported = useHas("notices.list");
  const handoffs = useHas("browser.chat_handoffs");

  useLayoutEffect(() => {
    const desktop = window.__TAURI__ as Desktop | undefined;
    const invoke = desktop?.core?.invoke;
    const listen = desktop?.event?.listen;
    const local = window.__CHAUSAR__;
    const host = local?.url === server.url;
    if (
      !invoke ||
      !listen ||
      !local ||
      desktop?.window?.getCurrentWindow?.().label !== "main" ||
      (host && (!handoffs || local.platform !== "desktop" || local.token !== server.token)) ||
      !supported ||
      !online
    )
      return;

    const lifetime = new AbortController();
    let number: number | undefined;
    let unlisten: (() => void) | undefined;
    let busy = false;
    let changed = false;
    let opening = 0;
    const sameServer = () => {
      const selected = currentServer(servers.get());
      return selected?.url === server.url && selected.token === server.token;
    };
    const active = () =>
      !lifetime.signal.aborted &&
      engine.status.state === "online" &&
      sameServer() &&
      workspaceHere(server.id) === id;
    const read = (stillHere = active) => ({
      engine,
      workspace: { id, created_at },
      hindi: language === "hi",
      local: host,
      active: stillHere,
      signal: AbortSignal.any([lifetime.signal, AbortSignal.timeout(10_000)]),
    });

    const refresh = async () => {
      if (number === undefined || !active()) return;
      if (busy) {
        changed = true;
        return;
      }
      busy = true;
      changed = false;
      try {
        const snapshot = await joinedSnapshot(read());
        if (active() && !changed) await invoke("update_joined_notices", { number, snapshot });
      } catch {
        if (active()) await invoke("update_joined_notices", { number, snapshot: null }).catch(() => {});
      } finally {
        busy = false;
        if (changed) void refresh();
      }
    };

    const receive = async () => {
      if (number === undefined || !active()) return;
      let attempt = opening;
      const stillHere = () => opening === attempt && active();
      try {
        const click = await invoke("take_joined_notice", { number });
        if (!joinedClick(click) || !active()) return;
        attempt = ++opening;
        const path = await joinedDestination(read(stillHere), click);
        if (!stillHere()) return;
        if (path) go(path);
        else toast(t("This update is no longer available. Check Home for current work."));
      } catch {
        if (stillHere()) toast(t("Could not check this update. Reconnect and open Home."));
      }
    };

    const end = (number: number) => void invoke("end_joined_notices", { number }).catch(() => {});
    const stop = () => {
      if (lifetime.signal.aborted) return;
      lifetime.abort();
      if (number !== undefined) end(number);
      unlisten?.();
      unlisten = undefined;
    };
    const stopIfChanged = () => {
      if (!sameServer() || engine.status.state !== "online") stop();
    };
    const off = [
      servers.subscribe(stopIfChanged),
      windowComputer.subscribe(stopIfChanged),
      onNetworkChange(stopIfChanged),
      engine.onStatus(stopIfChanged),
      engine.onReset(stop),
      engine.onEvent((event) => {
        if (
          (!event.workspace_id || event.workspace_id === id) &&
          (host ? HANDOFF_TOPICS : TOPICS).has(event.topic)
        )
          void refresh();
      }),
    ];
    const timer = setInterval(() => void refresh(), EVERY);
    document.addEventListener("visibilitychange", refresh);
    window.addEventListener("pagehide", stop);
    void listen("joined-notice-clicked", receive)
      .then(async (release) => {
        if (lifetime.signal.aborted) return release();
        unlisten = release;
        const session = await invoke("begin_joined_notices");
        if (typeof session !== "number" || !Number.isSafeInteger(session) || session < 1) return;
        if (lifetime.signal.aborted) return end(session);
        number = session;
        await refresh();
        await receive();
      })
      .catch(stop);

    return () => {
      stop();
      off.forEach((unsubscribe) => unsubscribe());
      clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
      window.removeEventListener("pagehide", stop);
    };
  }, [engine, server, id, created_at, language, online, supported, handoffs]);
  // Home may be hidden for a reader without approvals.list. Clicks still
  // need a trusted receiver while the desk reconnects or its areas change.
  return window.__TAURI__ ? <DesktopNoticeClicks /> : null;
}
