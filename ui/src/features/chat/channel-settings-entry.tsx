import { Settings2 } from "lucide-react";
import { type Conversation, useHasAll, useWorkspace } from "@/engine";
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

export function ChannelSettingsButton({ chat }: { chat: Conversation }) {
  const current = usePanelChat();
  const allowed = useChannelSettingsAccess();
  const target = channelSettingsTarget(chat, current, useWorkspace().id);
  return allowed && target ? (
    <IconButton
      icon={Settings2}
      label={t("Open team chat settings")}
      onClick={() => openPanel("channel-settings", target)}
    />
  ) : null;
}
