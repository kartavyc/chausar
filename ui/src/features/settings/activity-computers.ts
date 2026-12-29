import { useEffect, useState } from "react";
import { usePrivateOnly } from "@/engine/network";
import { type Server, servers } from "@/engine/servers";
import { availableComputers, localComputer } from "@/features/agents/computer-list";
import { useStore } from "@/kit/store";
import type { Filter } from "./activity-preference";

export const filterKey = (filter: Filter) =>
  typeof filter === "string" ? filter : filter.computer.join(".");
type Computer = { server: Server; key: { computer: number[] } };

// Login changes and recycled addresses must never inherit a specific choice.
// Neither the credential nor the address or friendly name goes into the preference.
export async function computerKey(server: Server) {
  const bytes = new TextEncoder().encode(JSON.stringify(["activity-strip", server.url, server.token]));
  return { computer: Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))) };
}

export function useStripComputers() {
  const list = useStore(servers).servers;
  const privateMode = usePrivateOnly();
  const host = window.__CHAUSAR__;
  const [ready, setReady] = useState<{
    list: Server[];
    privateMode: boolean;
    host: typeof host;
    computers: Computer[];
  }>();
  useEffect(() => {
    if (!host) return;
    let closed = false;
    const remote = availableComputers(list, host, privateMode).filter((s) => !localComputer(s, host));
    void Promise.all(remote.map(async (server) => ({ server, key: await computerKey(server) })))
      .then((computers) => {
        if (!closed) setReady({ list, privateMode, host, computers });
      })
      .catch(() => {
        if (!closed) setReady({ list, privateMode, host, computers: [] });
      });
    return () => {
      closed = true;
    };
  }, [list, privateMode, host]);
  // Drop a removed computer in this render, before resolving any new keys.
  return ready?.list === list && ready.privateMode === privateMode && ready.host === host
    ? ready.computers
    : undefined;
}
