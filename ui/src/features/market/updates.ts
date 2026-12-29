import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { useCall, useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import { store, useStore } from "@/kit/store";
import { useMay, useOwner } from "@/shell/role";

// A local folder edit or a change from another client can reach a review
// before a refresh event. Refresh reads in this workspace only.
export function useRefreshCatalog() {
  const cache = useQueryClient();
  const ws = useWorkspace();
  return () => {
    for (const op of [
      "market.get",
      "market.installation",
      "market.installed",
      "market.search",
      "market.suggest",
    ])
      void cache.invalidateQueries({ queryKey: [op, ws.id] });
  };
}

// Only the ids the owner chose on this device and when we last tried. No addresses,
// credentials or package data. Each workspace on each server has its own choices.
const checks = store<Record<string, Record<string, number>>>("chausar.market-checks", {});
function useScope() {
  return JSON.stringify([useCurrentServer().id, useWorkspace().id]);
}

export function useChecks() {
  const scope = useScope();
  const enabled = useStore(checks, (x) => x[scope]);
  return {
    enabled,
    set(id: string, on: boolean) {
      checks.set((all) => {
        const next = { ...all[scope] };
        if (on) next[id] = 0;
        else delete next[id];
        return { ...all, [scope]: next };
      });
    },
  };
}

function useChecking() {
  const { enabled } = useChecks();
  const owner = useOwner();
  const may = useMay("market.source_refresh");
  return !!(owner && may && enabled && Object.keys(enabled).length);
}

export function useUpdates() {
  const enabled = useChecking();
  const found = useOp("market.installed", { updates: true }, { enabled });
  return enabled ? (found.data?.items.filter((x) => x.update).length ?? 0) : 0;
}

export function MarketWatch() {
  const scope = useScope();
  const changes = useStore(checks, (x) => x[scope]);
  const on = useChecking();
  const online = useStatus().state === "online";
  const sources = useOp("market.sources", {}, { enabled: on });
  const call = useCall();
  useEffect(() => {
    if (!on || !online || !sources.data) return;
    const check = () => {
      if (document.hidden || !navigator.onLine) return;
      const now = Date.now();
      for (const s of sources.data) {
        if (s.kind !== "address") continue;
        const last = checks.get()[scope]?.[s.id];
        if (last === undefined || (last > 0 && last <= now && now - last < 86_400_000)) continue;
        // Count failures too. The source records its problem and keeps the last
        // good copy. A refresh never invokes an installation or an update.
        checks.set((all) => ({ ...all, [scope]: { ...all[scope], [s.id]: now } }));
        void call("market.source_refresh", { id: s.id }).catch(() => undefined);
      }
    };
    check();
    const timer = window.setInterval(check, 60_000);
    document.addEventListener("visibilitychange", check);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", check);
    };
  }, [on, online, changes, scope, sources.data, call]);
  return null;
}
