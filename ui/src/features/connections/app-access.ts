import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useMemo } from "react";
import type { McpServer } from "@/contracts";
import { useWorkspace } from "@/engine";
import { forConnector } from "./browser-route";

const tag = (s: McpServer, name: string) => JSON.stringify([s.id, s.updated_at, name]);
type Checks = Record<string, number>;
// A short-lived hint for the list, never a credential or an authorization decision.
// Replacing a server, signing out, or changing workspace makes old checks inapplicable.
export function useAppAccess() {
  const workspace = useWorkspace().id;
  const key = useMemo(() => ["verified-apps", workspace], [workspace]);
  const client = useQueryClient();
  const { data } = useQuery<Checks>({ queryKey: key, enabled: false });
  const remember = useCallback(
    (s: McpServer, name: string, linked: boolean) => {
      const entry = tag(s, name);
      const until = linked ? Date.now() + 300000 : 0;
      client.setQueryData<Checks>(key, (old) => ({ ...old, [entry]: until }));
      if (linked)
        window.setTimeout(() => {
          client.setQueryData<Checks>(key, (old) => (old?.[entry] === until ? { ...old, [entry]: 0 } : old));
        }, 300000);
    },
    [key, client],
  );
  function verified(s: McpServer, name: string) {
    return (data?.[tag(s, name)] ?? 0) > Date.now();
  }
  return {
    remember,
    verified,
    ready(id: string, servers: McpServer[]) {
      const route = forConnector(id);
      if (!route) return false;
      const { dest, via, authorize } = route;
      return servers.some(
        (s) =>
          s.enabled &&
          !s.asking &&
          s.state === "ready" &&
          !s.account_of &&
          s.transport.kind === "http" &&
          !Object.keys(s.transport.headers ?? {}).length &&
          s.transport.url.replace(/\/$/, "") === dest.url.replace(/\/$/, "") &&
          (!authorize || s.signed_in) &&
          (!via || verified(s, via)),
      );
    },
  };
}
