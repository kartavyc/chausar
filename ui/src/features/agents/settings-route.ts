import { ui } from "@/shell/layout";
import { go } from "@/shell/router";

export type AgentTab = "about" | "preferences" | "notifications" | "manage";

export function profilePath(id: string, tab: Exclude<AgentTab, "manage"> = "about") {
  return "/agents/" + encodeURIComponent(id) + (tab === "about" ? "" : "?tab=" + tab);
}

// Keep one panel per agent, even when it is already open or kept beside another chat.
export function openAgentSettings(id: string, tab: AgentTab) {
  const query = new URLSearchParams(location.search);
  const panel = "agent-settings:" + id;
  const replace = query.get("panel") === panel;
  query.set("panel", panel);
  query.set("agentTab", id + ":" + tab);
  ui.set((v) => ({ ...v, nav: false }));
  go(location.pathname + "?" + query, { replace });
}

export function requestedTab(query: URLSearchParams, id: string) {
  if (query.get("panel") !== "agent-settings:" + id) return;
  return (["about", "preferences", "notifications", "manage"] as const).find(
    (tab) => query.get("agentTab") === id + ":" + tab,
  );
}
