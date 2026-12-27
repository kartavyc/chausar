import { useMemo } from "react";
import { useOp } from "@/engine";

/** Titles for the tools, agents and workflows that steps mention by name or id. */
export function useNames() {
  const palette = useOp("workflows.palette", {}, { topics: ["connections", "mcp_servers"] });
  const agents = useOp("agents.list", { include_archived: true });
  const flows = useOp("workflows.list", {});
  return useMemo(() => {
    const tools = new Map(palette.data?.tools.map((x) => [x.name, x]));
    const team = new Map(agents.data?.map((a) => [a.id, a]));
    const others = new Map(flows.data?.workflows.map((w) => [w.id, w]));
    return {
      palette: palette.data,
      tools,
      team: agents.data?.filter((a) => a.state !== "archived" && !a.hidden) ?? [],
      flows: flows.data?.workflows ?? [],
      tool: (name: string) => tools.get(name)?.title,
      agent: (id: string) => team.get(id)?.name,
      workflow: (id: string) => others.get(id)?.title,
      event: (topic: string, event?: string) =>
        palette.data?.events.find((e) => e.topic === topic && e.event === event)?.title,
    };
  }, [palette.data, agents.data, flows.data]);
}
export type Names = ReturnType<typeof useNames>;
