import type { QueryClient } from "@tanstack/react-query";

// A read marker belongs to one reader. Local windows can refresh from their own connection
// without putting the reader, chat, workspace or even the count in the shared event stream.
const channels = new WeakMap<QueryClient, BroadcastChannel>();
const queries = new Set(["conversations.get", "conversations.list", "agents.get", "agents.list"]);
function refresh(client: QueryClient, workspace?: string) {
  void client.invalidateQueries({
    predicate: ({ queryKey: [op, ws] }) => queries.has(String(op)) && (!workspace || workspace === ws),
  });
}

export function readCountsChanged(client: QueryClient, workspace: string) {
  refresh(client, workspace);
  channels.get(client)?.postMessage(null);
}

export function listenForReads(client: QueryClient) {
  let channel: BroadcastChannel | undefined;
  const check = () => refresh(client);
  try {
    channel = new BroadcastChannel("chausar.read-counts");
    channels.set(client, channel);
    channel.onmessage = check;
  } catch {
    // Some webviews do not support local channels. Refresh on focus there too.
  }
  window.addEventListener("focus", check);
  return () => {
    window.removeEventListener("focus", check);
    channels.delete(client);
    channel?.close();
  };
}
