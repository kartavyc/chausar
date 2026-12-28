import { useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";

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
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"], enabled: local && online });
  const compatible = useHasAll([
    "browser.status",
    "browser.private_open",
    "browser.private_frame",
    "browser.private_act",
    "browser.private_close",
  ]);
  const canCheck =
    local &&
    online &&
    compatible &&
    !me.error &&
    me.data?.host_owner === true &&
    me.data.role === "owner" &&
    workspace.state === "active";
  const browser = useOp("browser.status", {}, { enabled: canCheck });
  return canCheck && !browser.error && browser.data?.private_available === true;
}
