import type { McpTool, Policy, Scope } from "@/contracts";

/** The allowance follows the reviewed definition on this installation, never the name alone. */
export function toolAllowance(tool: McpTool): Scope | undefined {
  if (!tool.classified || !tool.access_id || ["spend", "admin", "delete"].includes(tool.effect)) return;
  return { tools: [tool.tool], object_ids: [tool.access_id], effects: [tool.effect] };
}

export const accessTitle = (tool: McpTool) => "MCP · " + tool.tool + " · ";

export function sameToolRule(policy: Policy, tool: McpTool, agentId?: string) {
  const s = policy.scope;
  return (
    policy.title.startsWith(accessTitle(tool)) &&
    policy.origin === "owner" &&
    policy.enabled &&
    s.tools?.length === 1 &&
    s.tools[0] === tool.tool &&
    (agentId ? s.agent_ids?.length === 1 && s.agent_ids[0] === agentId : !s.agent_ids?.length) &&
    !s.workflow_ids?.length &&
    !s.recipients?.length &&
    !s.connectors?.length &&
    !Object.values(policy.limits).some((v) => v != null) &&
    (policy.rule === "allow"
      ? !!tool.access_id &&
        s.object_ids?.length === 1 &&
        s.object_ids[0] === tool.access_id &&
        s.effects?.length === 1 &&
        s.effects[0] === tool.effect
      : !s.effects?.length && !s.object_ids?.length)
  );
}
