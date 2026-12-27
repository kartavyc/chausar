import { useEffect, useState } from "react";
import type { Input, Output } from "@/engine";
import { engineFetch } from "@/engine/network";
import type { Server } from "@/engine/servers";

type Read = "workspaces.list" | "conversations.list";
async function read<N extends Read>(
  server: Server,
  op: N,
  input: Input<N>,
  signal: AbortSignal,
  workspace?: string,
) {
  const headers = new Headers({
    authorization: `Bearer ${server.token}`,
    "content-type": "application/json",
  });
  if (workspace) headers.set("x-chausar-workspace", workspace);
  const response = await engineFetch(server.url, `/api/op/${op}`, {
    method: "POST",
    headers,
    body: JSON.stringify(input),
    signal,
  });
  if (!response.ok) return undefined;
  return ((await response.json()) as { ok?: Output<N> }).ok;
}

async function hasUnread(server: Server, signal: AbortSignal) {
  const spaces = await read(server, "workspaces.list", {}, signal);
  for (const workspace of spaces ?? []) {
    if (workspace.state !== "active") continue;
    const limit = 100;
    let before: NonNullable<Input<"conversations.list">["history"]>["before"];
    for (;;) {
      const chats = await read(
        server,
        "conversations.list",
        { limit, history: { before } },
        signal,
        workspace.id,
      );
      if (!chats) break;
      if (chats.some((chat) => chat.unread > 0)) return true;
      const last = chats.at(-1);
      if (!last || chats.length < limit) break;
      before = { pinned: last.pinned, last_at: last.last_at, id: last.id };
    }
  }
  return false;
}

/** Retain only a badge for the current login. One-off reads keep the chooser's agent feed lazy. */
export function useComputerUnread(server: Server) {
  const [unreadFrom, setUnreadFrom] = useState<Server>();
  useEffect(() => {
    const lifetime = new AbortController();
    let checking = false;
    const refresh = async () => {
      if (document.hidden || checking) return;
      checking = true;
      const signal = AbortSignal.any([lifetime.signal, AbortSignal.timeout(5000)]);
      const unread = await hasUnread(server, signal).catch(() => false);
      if (!lifetime.signal.aborted) setUnreadFrom(unread ? server : undefined);
      checking = false;
    };
    void refresh();
    const timer = setInterval(refresh, 8000);
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      lifetime.abort();
      clearInterval(timer);
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [server]);
  return unreadFrom === server;
}
