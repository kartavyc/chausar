import type { Agent } from "@/contracts";

/** Match the agent tool list. A trailing wildcard matches a prefix. */
export function allowsTool({ tools }: { tools?: string[] }, name: string) {
  return (
    !tools?.length ||
    tools.some((tool) => tool === name || (tool.endsWith("*") && name.startsWith(tool.slice(0, -1))))
  );
}

/** Any of these can change what the confirmation would allow. */
export function reviewedAccess(a: Agent) {
  return {
    expected_name: a.name,
    expected_autonomy: a.autonomy ?? "prepare",
    expected_tools: a.tools ?? [],
    expected_network: a.network ?? false,
    expected_extra_dirs: a.extra_dirs ?? [],
  };
}
