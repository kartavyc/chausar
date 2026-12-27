import { useOp } from "@/engine";

// The engine lists pins first. Keep a small shared read for Home and Quick switch.
// Ask for the usual Chat list only when pins crowd out recents or the short
// page is too small for Home to count unread conversations.
export function useRecentChats(includeUnread = false, enabled = true) {
  const topics = ["conversations", "messages", "runs"];
  const short = useOp("conversations.list", { limit: 24 }, { topics, enabled });
  const more = enabled && short.data?.length === 24 && (includeUnread || short.data[21]?.pinned === true);
  const longer = useOp("conversations.list", {}, { topics, enabled: more });
  return more && !short.error ? longer : short;
}
