import { reportOf } from "./report-data";
import { useQuery } from "@tanstack/react-query";
import type { Dashboard, Page } from "@/contracts";
import { opQuery, useEngine, useHas, useStatus, useWorkspace, type EngineError } from "@/engine";
import { isPin } from "./pinned";

/** A changed board must not relabel earlier results. Release record pages when
 * they close or disconnect and start with the current reader on reconnect. */
export function useBoardData(d: Dashboard, page: Page | undefined, live = false) {
  const online = useStatus().state === "online";
  const has = useHas("dashboards.data");
  const privateRows = d.restricted || !!reportOf(page) || page?.widgets?.some((w) => w.kind === "records");
  const options = opQuery(
    useEngine(),
    useWorkspace().id,
    "dashboards.data",
    { id: d.id, page: page?.id ?? null },
    [
      "objects",
      "object_types",
      "permissions",
      "runs",
      "tasks",
      "workflows",
      "invoices",
      "payments",
      "insights",
      "devices",
      "workspaces",
      ...(page?.widgets?.some(isPin) ? ["messages", "conversations"] : []),
    ],
  );
  return useQuery<Record<string, unknown>, EngineError>({
    ...options,
    queryKey: [...options.queryKey, d.version],
    ...(privateRows
      ? { queryKey: [...options.queryKey, d.version, online], gcTime: 0, refetchOnMount: "always" as const }
      : {}),
    enabled: has && (!privateRows || online),
    refetchInterval: live ? 15_000 : 60_000,
  });
}
