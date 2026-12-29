import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { type Server, recovering } from "@/engine/servers";
import { computerKey, selectWindowComputer } from "@/features/agents/computer-window";
import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { useAgentAccess, useCan } from "@/shell/role";
import { agentWindowId, dockWindow, hasDock } from "./dock-window";

const lifetime = 15_000;
const pending = (key: string) => "chausar.dock.open.v2." + key;
const computer = (key: string) => "chausar.dock.computer.v1." + key;
const resume = (key: string) => "chausar.dock.agent.v1." + key;
const thread = (key: string) => "chausar.dock.thread.v1." + key;
const id = (value: unknown): value is string =>
  typeof value === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value);
export type Target = { agent: string; chat?: string };

export function useDockScope() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  if (!me.data || me.error || (me.data.workspaces && !me.data.workspaces.includes(ws.id))) return;
  return JSON.stringify([server.url, ws.id, me.data.device_id ?? null, me.data.role]);
}

// A label is also the mailbox address. Partition even indistinguishable owner
// logins without putting credentials, names or paths in window state or IPC.
export async function agentWindowKey(scope: string, token: string, agent: string) {
  if (!token || !id(agent)) throw new Error("Invalid agent window");
  const bytes = new TextEncoder().encode(JSON.stringify(["chausar.agent-window.v1", scope, token, agent]));
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export function useAgentWindow() {
  const scope = useDockScope();
  const server = useCurrentServer();
  const access = useAgentAccess();
  const can = useCan();
  if (
    !scope ||
    server.login ||
    !hasDock() ||
    new URLSearchParams(location.search).get("compact") === "1" ||
    !can("conversations.get") ||
    !can("messages.list") ||
    !can("agents.list")
  )
    return;
  return (agent: string, chat?: string) => {
    if (access([agent], "view")) void launchAgent(scope, server.token, { agent, chat }, server);
  };
}

// A dedicated chat can belong to a different computer than the shared
// default. Select only that saved login before mounting the engine. The
// normal handoff below still verifies the workspace, reader and agent.
export async function takeAgentComputer() {
  const key = agentWindowId();
  if (!key || recovering() || !window.__CHAUSAR__) return;
  try {
    const raw = localStorage.getItem(pending(key));
    const request = raw && JSON.parse(raw);
    if (raw && (!Number.isSafeInteger(request.at) || Math.abs(Date.now() - request.at) > lifetime)) return;
    const target = raw ? request.computer : sessionStorage.getItem(computer(key));
    if (typeof target === "string") await selectWindowComputer(target);
  } catch {
    // Without a verified scope the dedicated chat stays unavailable.
  }
}

export async function launchAgent(scope: string, token: string, { agent, chat }: Target, server?: Server) {
  try {
    const key = await agentWindowKey(scope, token, agent);
    const address = pending(key);
    const computer = server && (await computerKey(server));
    const raw = JSON.stringify({ agent, chat, computer, at: Date.now(), request: crypto.randomUUID() });
    localStorage.setItem(address, raw);
    const clear = () => {
      try {
        if (localStorage.getItem(address) === raw) localStorage.removeItem(address);
      } catch {
        // Expiry is checked by the receiving window too.
      }
    };
    window.setTimeout(clear, lifetime);
    dockWindow({ action: "open", key }, clear);
  } catch {
    toast(t("Could not change the agent dock. Try opening it again."));
  }
}

// The initial handoff survives native startup. A reload may resume only its
// own window's verified agent. A focus event never replays an old request.
export async function takeDockTarget(
  key: string,
  scope: string,
  token: string,
  initial: boolean,
  live: () => boolean,
): Promise<Target | null | undefined> {
  try {
    const address = pending(key);
    const raw = localStorage.getItem(address);
    if (!raw && !initial) return;
    const request = raw ? JSON.parse(raw) : { agent: sessionStorage.getItem(resume(key)) };
    if (
      !id(request.agent) ||
      (request.chat !== undefined && !id(request.chat)) ||
      (raw && (!Number.isSafeInteger(request.at) || Math.abs(Date.now() - request.at) > lifetime)) ||
      (await agentWindowKey(scope, token, request.agent)) !== key
    )
      return null;
    if (!live() || localStorage.getItem(address) !== raw) return;
    if (raw) localStorage.removeItem(address);
    sessionStorage.setItem(resume(key), request.agent);
    if (typeof request.computer === "string") sessionStorage.setItem(computer(key), request.computer);
    const saved = initial ? localStorage.getItem(thread(key)) : null;
    return { agent: request.agent, chat: request.chat ?? (id(saved) ? saved : undefined) };
  } catch {
    return null;
  }
}

// Use a separate record for each agent. Updating the floating dock's shared
// preferences would also move its open chat and race another agent's write.
export function rememberThread(key: string, chat: string) {
  try {
    localStorage.setItem(thread(key), chat);
  } catch {
    // The current window still owns its selection in memory.
  }
}
