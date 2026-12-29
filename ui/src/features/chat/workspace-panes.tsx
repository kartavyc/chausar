import { FolderOpen, MessagesSquare, Settings2, SquareTerminal } from "lucide-react";
import { useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { BrowserBeside } from "@/features/browser/beside";
import { agentRoot, directAgent, useAgentTerminal } from "@/features/files/agent-scope";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Load } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { openPanel, Panel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { usePath } from "@/shell/router";
import { ResultsPicker } from "./results-picker";
import { SideChats } from "./side-chats";
import { threadChannel } from "./thread-list";
import {
  channelMemoryTarget,
  channelSettingsTarget,
  useChannelMemoryAccess,
  useChannelSettingsAccess,
} from "./channel-settings-entry";
import { memberNoticeAgent, useMemberNoticeAccess } from "@/features/agents/member-notice-access";

export default function WorkspacePanes({ id }: PanelProps) {
  const current = usePath("/chat/:id")?.id === id;
  const can = useCan();
  const allowed = current && can("conversations.get");
  const query = useOp("conversations.get", { id }, { enabled: allowed, topics: ["conversations", "agents"] });
  const { byId } = useAgents();
  const owner = useOwner();
  const memberNoticeAccess = useMemberNoticeAccess();
  const editChannel = useChannelSettingsAccess();
  const readMemory = useChannelMemoryAccess();
  const terminal = useAgentTerminal();
  const ws = useWorkspace().id;
  const files = useHas("files.list") && can("files.list");
  const threads = useHas("conversations.list") && can("conversations.list");
  const [results, showResults] = useState(false);
  return (
    <Panel title={t("Add a side tab")}>
      {!allowed ? (
        <Empty title={t("This chat is unavailable here. Check the active workspace.")} />
      ) : query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Load query={query}>
          {(chat) => {
            if (chat.id !== id || chat.workspace_id !== ws)
              return <Empty title={t("This chat is unavailable here. Check the active workspace.")} />;
            const agent = chat.agent_ids.length === 1 ? byId.get(chat.agent_ids[0]!) : undefined;
            const channel =
              (editChannel && channelSettingsTarget(chat, id, ws)) ||
              (readMemory && channelMemoryTarget(chat, id, ws));
            return (
              <div className="flex flex-col items-start gap-3">
                {files && (
                  <Button icon={FolderOpen} onClick={() => openPanel("workspace-files", ws)}>
                    {t("Workspace files")}
                  </Button>
                )}
                {threads && (
                  <Button icon={MessagesSquare} onClick={() => openPanel("chat-threads", id)}>
                    {threadChannel(chat) ? t("Discussions") : t("Threads")}
                  </Button>
                )}
                {can("messages.list") && (
                  <Button icon={FolderOpen} onClick={() => showResults(true)}>
                    {t("Files and results")}
                  </Button>
                )}
                {owner && <BrowserBeside chat={id} text />}
                {agent &&
                  ((owner && can("agents.get")) ||
                    (memberNoticeAgent(agent) && memberNoticeAccess(agent.id))) && (
                    <Button icon={Settings2} onClick={() => openPanel("agent-settings", agent.id)}>
                      {t("Agent settings")}
                    </Button>
                  )}
                {channel && (
                  <Button icon={Settings2} onClick={() => openPanel("channel-settings", channel)}>
                    {t("Team chat settings")}
                  </Button>
                )}
                {terminal &&
                  agent &&
                  directAgent(chat, id, ws) === agent.id &&
                  agentRoot(agent, agent.id, ws) && (
                    <Button icon={SquareTerminal} onClick={() => openPanel("agent-terminal", agent.id)}>
                      {t("Agent terminal")}
                    </Button>
                  )}
                <SideChats chat={chat} />
                {results && can("messages.list") && (
                  <ResultsPicker chat={chat} close={() => showResults(false)} />
                )}
              </div>
            );
          }}
        </Load>
      )}
    </Panel>
  );
}
