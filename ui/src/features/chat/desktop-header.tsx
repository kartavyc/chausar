import { PanelRightOpen, SlidersHorizontal, SquarePen } from "lucide-react";
import { useMemo, useState } from "react";
import type { Conversation } from "@/contracts";
import { useBeside } from "@/features/plans/beside";
import { t } from "@/i18n";
import { Button, Dialog, type MenuItem } from "@/kit";
import { closePanel, openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { AgentModel } from "./agent-model";
import { PinnedHere } from "./find";
import { type ChatFind, FindHereButton } from "./find-here";
import { useLastReply } from "./last-reply";
import { useOpenTranscript } from "./live";
import { directoryEntries } from "./results";
import { ConversationMenu } from "./menu";
import { TeamButton } from "./team";
import { NamedChatTools } from "./tool-button";

export function DesktopHeader({
  chat,
  find,
  revisitPin,
  showUsage,
  full,
}: {
  chat: Conversation;
  find: ChatFind;
  revisitPin: () => void;
  showUsage: () => void;
  full?: number;
}) {
  const can = useCan();
  const reply = useLastReply(chat);
  const [work, ...related] = useBeside(chat.id);
  const { messages, reader } = useOpenTranscript(chat.id);
  // Promote a real attachment, file receipt or structured view. The full
  // directory, including older messages, is always available on demand.
  const eligible = !work && !!reader && can("messages.list");
  const showResults = useMemo(
    () =>
      eligible &&
      messages.some((m) => {
        if (m.workspace_id !== chat.workspace_id || m.conversation_id !== chat.id || m.state === "writing")
          return false;
        const parts = m.parts.filter(
          (part) =>
            part.type === "file" ||
            part.type === "view" ||
            (part.type === "tool" && part.name.startsWith("files.")),
        );
        return parts.length > 0 && directoryEntries({ ...m, parts }).length > 0;
      }),
    [eligible, messages, chat.workspace_id, chat.id],
  );
  const { query } = usePlace();
  const active = work?.panel === query.get("panel");
  const [tools, setTools] = useState<URLSearchParams>();
  // A pin or task can navigate inside this same chat. Leave the destination
  // unobstructed, even if it is a second visit to the very same message.
  if (tools && tools !== query) setTools(undefined);
  const items: MenuItem[] = [
    reply,
    ...related,
    can("conversations.get") && {
      label: t("Add a side tab"),
      icon: PanelRightOpen,
      onSelect: () => openPanel("chat-panes", chat.id),
    },
    can("messages.list") && {
      label: t("Chat tools"),
      icon: SlidersHorizontal,
      onSelect: () => setTools(query),
    },
    can("conversations.create") && {
      label: t("New conversation"),
      icon: SquarePen,
      onSelect: () => go("/chat/new"),
    },
  ];
  return (
    <>
      <FindHereButton find={find} />
      {work && (
        <Button
          kind="ghost"
          icon={work.icon}
          aria-label={work.label}
          title={work.label}
          aria-pressed={active}
          className="text-sm! aria-pressed:bg-accent-soft aria-pressed:text-accent-text @max-[36rem]/chat:w-8 @max-[36rem]/chat:px-0! @max-[36rem]/chat:touch:w-10"
          onClick={active ? closePanel : work.onSelect}
        >
          <span className="@max-[36rem]/chat:hidden">{work.label}</span>
        </Button>
      )}
      <ConversationMenu conversation={chat} showUsage={showUsage} header={{ items, full, showResults }} />
      {tools && can("messages.list") && (
        <Dialog open width="sm" title={t("Chat tools")} onOpenChange={() => setTools(undefined)}>
          <div className="flex flex-col gap-1 [&>button]:h-auto [&>button]:min-h-10 [&>button]:justify-start [&>button]:gap-2.5 [&>button]:text-start [&>button]:whitespace-normal [&>button>svg]:shrink-0">
            <NamedChatTools value>
              <PinnedHere
                conversation={chat}
                revisit={() => {
                  setTools(undefined);
                  revisitPin();
                }}
              />
              <TeamButton conversation={chat} />
              <AgentModel chat={chat} />
            </NamedChatTools>
          </div>
        </Dialog>
      )}
    </>
  );
}
