import { useAgents } from "@/features/agents/use-agents";
import { usePlace, usePath, useQueryValue } from "@/shell/router";
import { useDraftKey } from "./drafts";

export type NewChatArea = "new" | `new:${string}`;

// With no conversation ID yet, the ordered recipients identify the draft.
// The first agent answers first. Keep the existing key for the default lead.
export function newChatArea(ids: string[], lead?: string): NewChatArea {
  return !ids.length || (ids.length === 1 && ids[0] === lead) ? "new" : `new:${JSON.stringify(ids)}`;
}

export function useNewChat() {
  const agents = useAgents();
  const [asked, setAsked] = useQueryValue("with");
  const picked = asked ? [...new Set(asked.split(","))] : [];
  return {
    ...agents,
    picked,
    area: newChatArea(picked, agents.lead?.id),
    setPicked: (ids: string[]) => setAsked(ids.join(",")),
  };
}

// A browser beside New chat adds its selection to that composer's draft.
export function useBrowserDraft() {
  const { path } = usePlace();
  const chat = usePath("/chat/:id")?.id ?? (path === "/chat" ? "new" : undefined);
  const { area } = useNewChat();
  return { chat, draft: useDraftKey(chat === "new" ? area : (chat ?? "new")) };
}
