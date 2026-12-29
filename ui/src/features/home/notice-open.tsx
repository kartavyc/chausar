// No activation grants access. A retry repeats only the live checks, and only
// while this window still belongs to the same reader and workspace.
import { allChatsPath } from "@/features/chat/history-layout";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import {
  useChosenWorkspace,
  useCurrentServer,
  useEngine,
  useHas,
  useHasAll,
  useWorkspace,
  workspaceHere,
} from "@/engine";
import { currentServer, savedUnchanged, servers } from "@/engine/servers";
import { openComputerAgents } from "@/features/agents/open-computer";
import { t } from "@/i18n";
import { toast } from "@/kit";
import { go } from "@/shell/router";
import { type Click, isClick, resolveNotice, sourceServer } from "./notice-access";

export { clickFor } from "./notice-access";

type Desktop = {
  core?: { invoke: (command: string) => Promise<unknown> };
  window?: { getCurrentWindow?: () => { label: string } };
};
const bridge = () => window.__TAURI__ as Desktop | undefined;
const allowed = async () => (await bridge()?.core?.invoke("notice_open_allowed")) === true;
const fallback = "notice-open";

// A deliberate switch remounts EngineProvider. Retain only the opaque
// receipt, once, in this window. No route goes in storage or history.
let switching: { target: Click; server: string; until: number } | undefined;

export function useOpenNotice() {
  const client = useQueryClient();
  const engine = useEngine();
  const server = useCurrentServer();
  const here = useWorkspace().id;
  const home = useHas("approvals.list");
  const chat = useHasAll(["conversations.list", "messages.list", "messages.send"]);
  const [, choose] = useChosenWorkspace();
  const serial = useRef(0);
  const live = useRef(false);
  useLayoutEffect(() => {
    live.current = true;
    serial.current++;
    const invalidate = () => {
      serial.current++;
    };
    const stop = engine.onReset(invalidate);
    window.addEventListener("pagehide", invalidate);
    return () => {
      stop();
      window.removeEventListener("pagehide", invalidate);
      live.current = false;
    };
  }, [engine, here]);
  return useCallback(
    async (target: Click) => {
      const id = ++serial.current;
      const native = "source" in target;
      const active = () => {
        const now = currentServer(servers.get());
        return (
          live.current &&
          serial.current === id &&
          now?.id === server.id &&
          now.url === server.url &&
          now.token === server.token &&
          workspaceHere(server.id) === here &&
          (!native || savedUnchanged(servers.get()))
        );
      };
      if (!active()) return;
      const unavailable = () => {
        if (!active()) return;
        toast({
          title: home
            ? t("This update is no longer available. Check Home for current work.")
            : t("This update is no longer available."),
          about_key: fallback,
          action:
            home || chat
              ? {
                  label: home ? t("Home") : t("All chats"),
                  run: () => {
                    if (active()) go(home ? "/" : allChatsPath());
                  },
                }
              : undefined,
        });
      };
      const local = window.__CHAUSAR__;
      const host = local?.url === server.url && local.token === server.token;
      const check = async (retry: boolean) => {
        if (!active()) return;
        try {
          if (native) {
            if (target.source === "unavailable" || !local || !(await allowed())) return unavailable();
            const original = await sourceServer(target, servers.get().servers, local);
            if (!active()) return;
            if (!original) return unavailable();
            if (original.id !== server.id) {
              if (original.login || server.login) return unavailable();
              toast({
                title: t("This update is on another server."),
                about_key: fallback,
                action: {
                  label: t("Switch server"),
                  run: () => {
                    if (!active()) return;
                    switching = { target, server: original.id, until: Date.now() + 30_000 };
                    if (!openComputerAgents({ server, workspace: here }, original)) {
                      switching = undefined;
                      unavailable();
                    }
                  },
                },
              });
              return;
            }
          } else if (window.__TAURI__ && !host) {
            toast(t("This notice came from this computer. Switch back to its server to see your work."));
            return;
          }
          if (engine.status.state !== "online") throw Object.assign(new Error(), { code: "unavailable" });
          const signal = AbortSignal.timeout(10_000);
          const valid = () => active() && engine.status.state === "online" && !signal.aborted;
          if (
            host &&
            window.__TAURI__ &&
            (native ? target.source === "computer" : target.kind === "computer" && !target.workspace_id)
          ) {
            const me = await engine.call("people.me", {}, { workspace: here, signal });
            if (me.host_owner && (!native || (await allowed())) && valid()) go("/settings/computer");
            else unavailable();
            return;
          }
          const result = await resolveNotice(target, {
            engine,
            signal,
            active: valid,
            desktop: !!window.__TAURI__,
            local: host,
          });
          if (!result || (native && !(await allowed())) || !valid()) return unavailable();
          // Gate must see the same active list before switching to a newly
          // available workspace. It otherwise defaults to its first row.
          client.setQueryData(["workspaces.list", null, {}], result.spaces);
          if (result.workspace !== here) choose(result.workspace);
          go(result.path);
        } catch (error) {
          if (!active()) return;
          const code = (error as { code?: string })?.code;
          if (
            engine.status.state === "denied" ||
            !retry ||
            !(code === "unavailable" || code === "timeout" || engine.status.state === "connecting")
          )
            return unavailable();
          let used = false;
          toast({
            title: t("Could not check this update. Reconnect and open Home."),
            about_key: fallback,
            stay: true,
            action: {
              label: t("Try again"),
              run: () => {
                if (used || !active()) return;
                used = true;
                void check(false);
              },
            },
          });
        }
      };
      await check(true);
    },
    [client, engine, server, here, home, chat, choose],
  );
}

export function DesktopNoticeClicks() {
  const open = useOpenNotice();
  const server = useCurrentServer();
  const latest = useRef(open);
  useLayoutEffect(() => {
    latest.current = open;
  }, [open]);
  useEffect(() => {
    const listen = window.__TAURI__?.event?.listen;
    const desktop = bridge();
    const invoke = desktop?.core?.invoke;
    const label = desktop?.window?.getCurrentWindow?.().label;
    if (!listen || !invoke || (label && label !== "main")) return;
    let disposed = false;
    let off: (() => void) | undefined;
    const receive = async () => {
      if (disposed) return;
      try {
        const click = await invoke("take_notice");
        if (!disposed && isClick(click)) await latest.current(click);
      } catch {
        // Older desktop shells only support simple navigation.
      }
    };
    void listen("notice-clicked", receive)
      .then((stop) => {
        if (disposed) return stop();
        off = stop;
        window.addEventListener("focus", receive);
        const held = switching;
        switching = undefined;
        if (held?.server === server.id && held.until >= Date.now()) void latest.current(held.target);
        void receive();
      })
      .catch(() => {});
    return () => {
      disposed = true;
      window.removeEventListener("focus", receive);
      off?.();
    };
  }, [server.id]);
  return null;
}
