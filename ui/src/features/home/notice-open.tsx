// A notification can outlive a sign-in, its workspace or the request itself.
// The notification carries no route. Open only a currently visible item in the
// original space, on the same server, using the current account's permissions.
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import type { NoticeLine } from "@/contracts";
import { opQuery, useChosenWorkspace, useCurrentServer, useEngine, useWorkspace } from "@/engine";
import { currentServer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { toast } from "@/kit";
import { go } from "@/shell/router";
import { destination } from "./notice-destination";

type Click = Pick<NoticeLine, "key" | "kind" | "at"> & { workspace_id: string; revision: string };

export function clickFor(workspace_id: string, n: NoticeLine): Click {
  return { workspace_id, key: n.key, kind: n.kind, revision: n.things[0] ?? "", at: n.at };
}

function isClick(value: unknown): value is Click {
  if (!value || typeof value !== "object") return false;
  const c = value as Partial<Click>;
  return (
    typeof c.workspace_id === "string" &&
    typeof c.kind === "string" &&
    typeof c.key === "string" &&
    typeof c.revision === "string" &&
    Number.isSafeInteger(c.at)
  );
}

export function useOpenNotice() {
  const client = useQueryClient();
  const engine = useEngine();
  const server = useCurrentServer();
  const here = useWorkspace().id;
  const [, choose] = useChosenWorkspace();
  const serial = useRef(0);
  const live = useRef(false);
  useLayoutEffect(() => {
    live.current = true;
    serial.current++;
    return () => {
      live.current = false;
    };
  }, []);
  return useCallback(
    async (target: Click) => {
      const id = ++serial.current;
      const active = () => {
        const now = currentServer(servers.get());
        return live.current && serial.current === id && now?.url === server.url && now.token === server.token;
      };
      if (!active()) return;
      if (
        window.__TAURI__ &&
        (window.__CHAUSAR__?.url !== server.url || window.__CHAUSAR__.token !== server.token)
      ) {
        toast(t("This notice came from this computer. Switch back to its server to see your work."));
        return;
      }
      if (window.__TAURI__ && target.kind === "computer" && !target.workspace_id) {
        go("/settings/computer");
        return;
      }
      const ws = target.workspace_id;
      const unavailable = () => toast(t("This update is no longer available. Check Home for current work."));
      if (!ws) return;
      try {
        const spaces = await client.fetchQuery({
          ...opQuery(engine, null, "workspaces.list", {}),
          staleTime: 0,
          retry: false,
        });
        if (!active()) return;
        if (!spaces.some((w) => w.id === ws && w.state === "active")) return unavailable();
        // A delivered briefing is consumed before the notice is shown. It
        // always opens Home and cannot choose a record or launch an action.
        let to: string | undefined = "/";
        if (target.kind !== "briefing") {
          const list = await engine.call("notices.list", {}, { workspace: ws });
          if (!active()) return;
          const fresh = list.list.find(
            (n) =>
              n.key === target.key &&
              n.kind === target.kind &&
              n.at === target.at &&
              n.things[0] === target.revision,
          );
          to = list.workspace_id === ws && fresh ? destination(fresh) : undefined;
        }
        if (!to) return unavailable();
        if (ws !== here) choose(ws);
        go(to);
      } catch {
        if (active()) toast(t("Could not check this update. Reconnect and open Home."));
      }
    },
    [client, engine, server, here, choose],
  );
}

type Desktop = { core?: { invoke: (command: string) => Promise<unknown> } };

export function DesktopNoticeClicks() {
  const open = useOpenNotice();
  useEffect(() => {
    const listen = window.__TAURI__?.event?.listen;
    const invoke = (window.__TAURI__ as Desktop)?.core?.invoke;
    if (!listen || !invoke) return;
    let disposed = false;
    let off: (() => void) | undefined;
    const receive = async () => {
      if (disposed) return;
      try {
        const click = await invoke("take_notice");
        if (!disposed && isClick(click)) await open(click);
      } catch {
        // Older desktop shells only support simple navigation.
      }
    };
    void listen("notice-clicked", receive)
      .then((stop) => {
        if (disposed) return stop();
        off = stop;
        void receive();
      })
      .catch(() => {});
    return () => {
      disposed = true;
      off?.();
    };
  }, [open]);
  return null;
}
