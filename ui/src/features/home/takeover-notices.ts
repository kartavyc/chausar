import type { NoticeLine } from "@/contracts";
import type { Engine } from "@/engine";

// A tab can be handed back and requested again in the same millisecond.
// Resolve the engine's current handoff request, never a tab URL or reason.
// Only the owner can read these events and browser.chat_handoffs.
export async function takeoverNotices(
  engine: Pick<Engine, "call">,
  options: { workspace: string; signal: AbortSignal },
): Promise<NoticeLine[]> {
  const tabs = await engine.call("browser.tabs", {}, options);
  const asked = tabs.filter((tab) => tab.state === "asked" && tab.live).slice(0, 8);
  if (!asked.length) return [];
  const agents = await engine.call("agents.list", {}, options);
  const result: NoticeLine[] = [];
  for (const tab of asked) {
    const events = await engine.call(
      "activity.list",
      { topics: ["browser_tabs"], entity_id: tab.id, limit: 30 },
      options,
    );
    const event = events.find(
      (e) =>
        e.workspace_id === options.workspace &&
        e.entity_id === tab.id &&
        e.topic === "browser_tabs" &&
        e.kind === "chat_handoff",
    );
    if (!event) continue;
    const data = event.data as { conversation?: unknown; request?: unknown; agent?: unknown } | null;
    const agent = agents.find((a) => a.id === data?.agent && a.workspace_id === options.workspace);
    if (
      !agent ||
      agent.hidden ||
      agent.state === "archived" ||
      !["everything", "needs_you"].includes(agent.reader_notify ?? agent.notify ?? "") ||
      typeof data?.conversation !== "string" ||
      !/^[a-zA-Z0-9_-]+$/.test(data.conversation) ||
      typeof data.request !== "string" ||
      !data.request
    )
      continue;
    const current = await engine.call(
      "browser.chat_handoffs",
      { conversation_id: data.conversation },
      options,
    );
    if (!current.some((r) => r.tab === tab.id && r.request === data.request && r.state === "asked" && r.live))
      continue;
    result.push({
      kind: "takeover",
      key: "handoff:" + data.request,
      things: [data.request],
      at: event.at,
      path: "/chat/" + data.conversation,
      title: "",
      body: "",
    });
  }
  return result;
}
