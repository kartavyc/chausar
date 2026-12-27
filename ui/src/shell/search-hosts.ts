import { useLayoutEffect, useMemo, useState } from "react";
import type { Workspace } from "@/contracts";
import { Engine } from "@/engine";
import { canConnect } from "@/engine/network";
import { type Server, servers } from "@/engine/servers";
import { useComputerBindings } from "@/features/agents/computer-keys";

export const searchTimeout = 4_000;

export type SearchHost = {
  server: Server;
  engine: Engine;
  phase: "loading" | "unavailable" | "ready";
  spaces: Workspace[];
  ops: ReadonlySet<string>;
};

export function maySearchHost(engine: Engine, server: Server) {
  return (
    engine.status.state === "online" &&
    canConnect(server.url) &&
    servers.get().servers.some((s) => s.id === server.id && s.url === server.url && s.token === server.token)
  );
}

/** Opening the workspace chooser discovers access. Discovery never carries the search text. */
export function useSearchHosts(expanded: boolean, current: Server) {
  const computers = useComputerBindings();
  const boxes = useMemo<SearchHost[]>(
    () =>
      expanded
        ? computers
            .filter(({ server }) => server.id !== current.id)
            .map(({ server }) => ({
              server,
              engine: new Engine(server),
              phase: "loading",
              spaces: [],
              ops: new Set(),
            }))
        : [],
    [expanded, current.id, computers],
  );
  const [reports, setReports] = useState(new Map<Engine, SearchHost>());
  useLayoutEffect(() => {
    const clean = boxes.map(({ server, engine }) => {
      let request: AbortController | undefined;
      const report = (phase: SearchHost["phase"], spaces: Workspace[] = [], ops = new Set<string>()) =>
        setReports((old) => {
          const next = new Map(
            boxes.flatMap((b) => {
              const result = old.get(b.engine);
              return result ? [[b.engine, result]] : [];
            }),
          );
          return next.set(engine, { server, engine, phase, spaces, ops });
        });
      const slow = setTimeout(() => report("unavailable"), searchTimeout);
      const discover = async () => {
        request?.abort();
        const pass = (request = new AbortController());
        const signal = AbortSignal.any([pass.signal, AbortSignal.timeout(searchTimeout)]);
        try {
          const opts = { signal };
          const [spaces, me, ops] = await Promise.all([
            engine.call("workspaces.list", {}, opts),
            engine.call("people.me", {}, opts),
            engine.call("system.operations", {}, opts),
          ]);
          if (signal.aborted || !maySearchHost(engine, server)) return;
          report(
            "ready",
            spaces.filter((w) => !me.workspaces || me.workspaces.includes(w.id)),
            new Set(ops.map((o) => o.name)),
          );
        } catch {
          if (!pass.signal.aborted) report("unavailable");
        }
      };
      const offStatus = engine.onStatus(() => {
        if (engine.status.state === "online") {
          clearTimeout(slow);
          report("loading");
          void discover();
        } else if (engine.status.state === "denied" || engine.status.attempt > 0) {
          request?.abort();
          report("unavailable");
        }
      });
      const offEvent = engine.onEvent((e) => {
        if (engine.status.state === "online" && (e.topic === "workspaces" || e.topic === "devices")) {
          report("loading");
          void discover();
        }
      });
      engine.open();
      return () => {
        request?.abort();
        clearTimeout(slow);
        offStatus();
        offEvent();
        engine.close();
      };
    });
    return () => clean.forEach((stop) => stop());
  }, [boxes]);
  return boxes.map((h) => reports.get(h.engine) ?? h);
}
