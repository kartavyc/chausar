import { useOp } from "@/engine";

// The engine lists pins first. Keep a small shared read for Home and Quick switch.
// Ask for the usual Chat list only if pins displaced the recent conversations.
export function useRecentChats() {
  const topics = ["conversations", "messages", "runs"];
  const short = useOp("conversations.list", { limit: 24 }, { topics });
  const more = short.data?.length === 24 && short.data[21]?.pinned === true;
  const longer = useOp("conversations.list", {}, { topics, enabled: more });
  return more && !short.error ? longer : short;
}
