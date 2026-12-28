import { Plug } from "lucide-react";
import { useMemo } from "react";
import type { McpServer, Message, Part } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

export function mcpReconnectFailure(part: Part) {
  if (part.type !== "error" || part.error.code !== "auth_required") return undefined;
  const data = part.error.data as { mcp_server?: unknown; mcp_reconnect_epoch?: unknown } | null;
  const id = data?.mcp_server;
  const epoch = data?.mcp_reconnect_epoch;
  if (typeof id !== "string" || !/^mcp_[a-z0-9_-]+$/i.test(id)) return undefined;
  if (typeof epoch === "string" && epoch) return { id, epoch };
  return undefined;
}

export function mcpReconnectFailures(messages: readonly Message[]) {
  return messages.flatMap((message) => {
    if (message.sender.kind !== "agent" && message.sender.kind !== "chausar") return [];
    return message.parts.flatMap((part) => {
      const target = mcpReconnectFailure(part);
      return target ? [{ ...target, message }] : [];
    });
  });
}

/** An MCP account has its own installation ID even when it shares an address with another. */
export function reconnectCards(
  reported: ReturnType<typeof mcpReconnectFailures>,
  servers: readonly McpServer[],
  workspace: string,
) {
  const byId = new Map(servers.map((server) => [server.id, server]));
  const seen = new Set<string>();
  const cards = new Map<string, McpServer[]>();
  for (const { id, epoch, message } of reported) {
    const server = byId.get(id);
    if (
      !server ||
      seen.has(id) ||
      server.workspace_id !== workspace ||
      message.workspace_id !== workspace ||
      !("reconnect_epoch" in server) ||
      server.reconnect_epoch !== epoch ||
      server.transport.kind !== "http" ||
      server.state === "removed" ||
      !server.enabled ||
      server.restricted ||
      server.asking ||
      (server.offered && !server.offered.current)
    )
      continue;
    seen.add(id);
    const row = cards.get(message.id) ?? [];
    row.push(server);
    cards.set(message.id, row);
  }
  return cards;
}

export function useMcpReconnectCards(messages: readonly Message[], workspace: string, enabled: boolean) {
  const owner = useOwner();
  const has = useHas("mcp.list");
  const reported = useMemo(() => (enabled ? mcpReconnectFailures(messages) : []), [enabled, messages]);
  const active = enabled && owner === true && has && canOpen("mcp") && reported.length > 0;
  const servers = useOp("mcp.list", {}, { enabled: active, topics: ["mcp_servers", "devices"] });
  return useMemo(
    () =>
      active && !servers.error && servers.data
        ? reconnectCards(reported, servers.data, workspace)
        : undefined,
    [active, reported, servers.data, servers.error, workspace],
  );
}

export function McpReconnectCard({ server }: { server: McpServer }) {
  return (
    <div className="my-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-3">
      <Plug className="shrink-0 text-fg2" size={18} aria-hidden />
      <div className="min-w-0 flex-1 basis-40">
        <p className="font-medium wrap-anywhere" dir="auto">
          {server.title}
        </p>
        <p role="status" className="text-sm text-fg2">
          {t("This tool server needs access again.")}
        </p>
      </div>
      <Button size="sm" onClick={() => openPanel("mcp", `${server.id}:reconnect`)}>
        {t("Review connection for {name}", { name: server.title })}
      </Button>
    </div>
  );
}
