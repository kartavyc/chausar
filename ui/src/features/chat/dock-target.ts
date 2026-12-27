import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { useCan } from "@/shell/role";
import { dockWindow, hasDock } from "./dock-window";

// One short-lived handoff also covers cold starts, before the native event listener exists.
// This holds only local IDs, never the text, attachments, account label or token.
const address = "chausar.dock.open.v1";
const lifetime = 15_000;
type Target = { agent: string; chat?: string };
export function useDockScope() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}).data;
  return me && JSON.stringify([server.url, ws.id, me.device_id ?? null, me.role]);
}

export function useAgentWindow() {
  const scope = useDockScope();
  const can = useCan();
  if (
    !scope ||
    !hasDock() ||
    new URLSearchParams(location.search).get("compact") === "1" ||
    !can("conversations.get") ||
    !can("messages.list") ||
    !can("agents.list")
  )
    return;
  return (agent: string, chat?: string) => {
    const raw = JSON.stringify({ scope, agent, chat, at: Date.now() });
    try {
      localStorage.setItem(address, raw);
    } catch {
      toast(t("Could not change the agent dock. Try opening it again."));
      return;
    }
    const clear = () => {
      if (localStorage.getItem(address) === raw) localStorage.removeItem(address);
    };
    window.setTimeout(clear, lifetime);
    dockWindow({ action: "open" }, clear);
  };
}

export function takeDockTarget(scope: string): Target | null | undefined {
  try {
    const raw = localStorage.getItem(address);
    if (!raw) return;
    localStorage.removeItem(address);
    const request = JSON.parse(raw);
    const id = (value: unknown) => typeof value === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value);
    if (
      request.scope === scope &&
      Number.isSafeInteger(request.at) &&
      Math.abs(Date.now() - request.at) <= lifetime &&
      id(request.agent) &&
      (request.chat === undefined || id(request.chat))
    ) {
      return { agent: request.agent, chat: request.chat };
    }
    toast(t("This chat is unavailable here. Check the active workspace."));
  } catch {
    toast(t("Could not change the agent dock. Try opening it again."));
  }
  return null;
}
