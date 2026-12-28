import type { Conversation } from "@/contracts";

export function threadChannel(chat: Conversation) {
  if (chat.kind !== "group" || chat.parent_id || chat.origin === "history_import") return undefined;
  return chat.channel_id ?? chat.id;
}

export function listedThreads(rows: Conversation[], chat: Conversation) {
  const channel = threadChannel(chat);
  const root = chat.parent_id ?? chat.id;
  const agent = chat.agent_ids.length === 1 ? chat.agent_ids[0] : undefined;
  return rows.filter((row) => {
    if (row.workspace_id !== chat.workspace_id || row.id === chat.id) return false;
    if (channel) return row.kind === "group" && row.channel_id === channel;
    if (row.channel_id || row.state === "archived") return false;
    if (row.kind === "side") return row.parent_id === root;
    return (
      row.kind === "direct" && agent !== undefined && row.agent_ids.length === 1 && row.agent_ids[0] === agent
    );
  });
}
