import type { Engine } from "./client";

export const chatLinkParameter = "chat-link";

export type ChatLink = { server: string; workspace: string; agent: string; conversation?: string };

const id = /^[A-Za-z0-9_-]{1,128}$/;
const origin = (value: string) =>
  /^https?:\/\//.test(value) && URL.canParse(value) && new URL(value).origin === value;

function valid(target: ChatLink) {
  return (
    origin(target.server) &&
    id.test(target.workspace) &&
    id.test(target.agent) &&
    (target.conversation === undefined
      ? target.agent !== "known"
      : id.test(target.conversation) && !["new", "people"].includes(target.conversation))
  );
}

export function chatLink(target: ChatLink, desktop: boolean): string | undefined {
  if (!valid(target)) return;
  const query = new URLSearchParams({
    [chatLinkParameter]: "1",
    server: target.server,
    workspace: target.workspace,
  });
  if (target.conversation) query.set("agent", target.agent);
  const path = target.conversation ? `/chat/${target.conversation}` : `/agents/${target.agent}`;
  return `${desktop ? "chausar://open" : target.server}${path}?${query}`;
}

export function chatLinkTarget(path: string, query: URLSearchParams): ChatLink | null {
  const [version] = query.getAll(chatLinkParameter);
  const [server] = query.getAll("server");
  const [workspace] = query.getAll("workspace");
  const agents = query.getAll("agent");
  if (
    version !== "1" ||
    !server ||
    !workspace ||
    [chatLinkParameter, "server", "workspace"].some((key) => query.getAll(key).length !== 1)
  )
    return null;
  const route = /^\/(chat|agents)\/([A-Za-z0-9_-]{1,128})$/.exec(path);
  const record = route?.[2];
  if (!record) return null;
  const target =
    route?.[1] === "chat"
      ? agents.length === 1 && agents[0] && { server, workspace, agent: agents[0], conversation: record }
      : agents.length === 0 && { server, workspace, agent: record };
  return target && valid(target) ? target : null;
}

/** Every record is read through the caller's current authenticated connection. */
export async function resolveChatLink(
  engine: Pick<Engine, "call" | "link">,
  target: ChatLink,
  signal: AbortSignal,
) {
  if (engine.link.url !== target.server) return null;
  const { workspace, agent, conversation } = target;
  const allowed = await engine.call("workspaces.list", {}, { signal });
  const exact = allowed.find((item) => item.id === workspace && item.state === "active");
  if (!exact) return null;
  const options = { workspace, signal };
  const profile = await engine.call("agents.get", { id: agent }, options);
  if (profile.workspace_id !== workspace || profile.id !== agent || profile.hidden) return null;
  if (!conversation) return { workspace: exact };
  const chat = await engine.call("conversations.get", { id: conversation }, options);
  if (
    chat.id !== conversation ||
    chat.workspace_id !== workspace ||
    !chat.agent_ids.includes(agent) ||
    chat.agent_access === "none"
  )
    return null;
  await engine.call("messages.list", { conversation_id: conversation, limit: 1 }, options);
  return {
    workspace: exact,
    archived: chat.state === "archived" || chat.channel_state === "archived" ? chat : undefined,
  };
}
