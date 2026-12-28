import { Settings2 } from "lucide-react";
import { type Conversation, useHas, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { IconButton } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { usePanelChat } from "./side-panel-chat";
import { threadChannel } from "./thread-list";

export function useChannelSettingsAccess() {
  const supported = useHasAll(["conversations.get", "conversations.channel", "conversations.set_channel"]);
  const owner = useOwner();
  const can = useCan();
  return supported && owner === true && can("conversations.get") && can("conversations.channel");
}

export function useChannelMemoryAccess() {
  const supported = useHas("conversations.channel_memories");
  const can = useCan();
  return supported && can("conversations.get") && can("conversations.channel_memories");
}

export function channelMemoryTarget(chat: Conversation, current: string | undefined, workspace: string) {
  return chat.state === "open" &&
    !chat.channel_id &&
    chat.agent_ids.length > 0 &&
    chat.agent_access !== "none"
    ? channelSettingsTarget(chat, current, workspace)
    : undefined;
}

export function channelSettingsTarget(chat: Conversation, current: string | undefined, workspace: string) {
  if (
    chat.id !== current ||
    chat.workspace_id !== workspace ||
    chat.state === "archived" ||
    chat.channel_state === "archived"
  )
    return undefined;
  return threadChannel(chat);
}

export function ChannelSettingsButton({ chat, settings }: { chat: Conversation; settings: boolean }) {
  const current = usePanelChat();
  const allowed = useChannelSettingsAccess();
  const memory = useChannelMemoryAccess();
  const workspace = useWorkspace().id;
  const target =
    (allowed && settings && channelSettingsTarget(chat, current, workspace)) ||
    (memory && channelMemoryTarget(chat, current, workspace));
  return target ? (
    <IconButton
      icon={Settings2}
      label={t("Open team chat settings")}
      onClick={() => openPanel("channel-settings", target)}
    />
  ) : null;
}
