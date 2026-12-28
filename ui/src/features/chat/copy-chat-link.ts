import { Link2 } from "lucide-react";
import {
  type Conversation,
  useCurrentServer,
  useEngine,
  useHasAll,
  useWorkspace,
  workspaceHere,
} from "@/engine";
import { chatLink } from "@/engine/chat-link";
import { currentServer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { toast, type MenuItem } from "@/kit";
import { useAgents } from "@/features/agents/use-agents";
import { useAgentAccess, useCan } from "@/shell/role";

export function useCopyChatLink() {
  const server = useCurrentServer();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const isCurrent = () => {
    const current = currentServer(servers.get());
    return (
      current?.url === server.url &&
      current.token === server.token &&
      workspaceHere(server.id) === workspace &&
      engine.getStatus().state === "online"
    );
  };
  return (agent: string, conversation?: string, stillVisible = () => true): MenuItem[] => {
    if (!navigator.clipboard?.writeText) return [];
    const target = { server: server.url, workspace, agent, conversation };
    const web = chatLink(target, false);
    if (!web) return [];
    const desktop = window.__CHAUSAR__ && chatLink(target, true);
    const item = (label: string, link: string): MenuItem => ({
      label,
      icon: Link2,
      onSelect: async () => {
        if (!isCurrent() || !stillVisible()) return;
        try {
          await navigator.clipboard.writeText(link);
          if (isCurrent() && stillVisible()) toast(t("Link copied"));
        } catch {
          if (isCurrent() && stillVisible()) toast(t("Couldn’t copy the link."));
        }
      },
    });
    const copy = conversation ? t("Copy chat link") : t("Copy agent link");
    return desktop
      ? [item(copy, desktop), item(conversation ? t("Copy chat web link") : t("Copy agent web link"), web)]
      : [item(copy, web)];
  };
}

export function useConversationLink(chat: Conversation): MenuItem[] {
  const copy = useCopyChatLink();
  const workspace = useWorkspace().id;
  const { byId } = useAgents();
  const can = useCan();
  const access = useAgentAccess();
  const ops = ["agents.get", "workspaces.list", "conversations.get", "messages.list"] as const;
  const supported = useHasAll(ops);
  const agent = chat.agent_ids.find((id) => {
    const profile = byId.get(id);
    return profile?.workspace_id === workspace && !profile.hidden;
  });
  const allowed =
    supported &&
    ops.every(can) &&
    chat.workspace_id === workspace &&
    chat.agent_access !== "none" &&
    access(chat.agent_ids, "view");
  return allowed && agent ? copy(agent, chat.id) : [];
}
