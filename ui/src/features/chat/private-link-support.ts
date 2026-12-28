import { useCurrentServer, useOp, useOperations, useStatus, useWorkspace } from "@/engine";

export function usePrivateChatLinkSupport() {
  const host = window.__CHAUSAR__;
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const online = useStatus().state === "online";
  const local =
    host?.platform === "desktop" &&
    host.url === server.url &&
    host.token === server.token &&
    ["127.0.0.1", "localhost", "[::1]"].includes(new URL(server.url).hostname);
  const eligible = local && online && workspace.state === "active";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"], enabled: eligible });
  const operations = useOperations();
  const compatible = [
    "people.me",
    "browser.status",
    "browser.private_open",
    "browser.private_frame",
    "browser.private_act",
    "browser.private_close",
  ].every((op) => operations.data?.has(op));
  const canCheck =
    eligible && compatible && !me.error && me.data?.host_owner === true && me.data.role === "owner";
  const browser = useOp("browser.status", {}, { enabled: canCheck });
  if (eligible && (operations.isPending || (compatible && me.isPending) || (canCheck && browser.isPending)))
    return undefined;
  return canCheck && !browser.error && browser.data?.private_available === true;
}
