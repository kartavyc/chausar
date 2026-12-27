import type { Conversation, Run } from "@/contracts";
import type { Engine } from "@/engine";
import { agentConversations } from "./agent-folders";

type Reader = Pick<Engine, "call">;

type Selection = {
  workspace: string;
  agent: string;
  active?: string;
  main?: string;
  beside?: string;
  canReadRuns: boolean;
  canReadTabs: boolean;
  signal: AbortSignal;
};

function needsDecision(chat: Conversation, agent: string, runs: Run[]) {
  return runs.some(
    (run) =>
      run.workspace_id === chat.workspace_id &&
      run.conversation_id === chat.id &&
      run.agent_id === agent &&
      run.state === "waiting" &&
      chat.active.some((r) => r.id === run.id && r.agent_id === agent && r.state === "waiting") &&
      run.waiting.some((w) => w.kind === "owner" || w.kind === "approval"),
  );
}

// A tab belongs to a workspace, not a conversation. Match the current handoff
// to the exact browser call. A different run by the same agent is not evidence.
async function takeovers(engine: Reader, unread: Conversation[], selection: Selection) {
  const { workspace, signal, agent } = selection;
  const opts = { workspace, signal };
  const found = new Set<string>();
  const tabs = await engine.call("browser.tabs", {}, opts);
  const asked = tabs.filter((t) => t.state === "asked" && (!t.agent_id || t.agent_id === agent));
  if (!asked.length) return found;
  const ids = new Set(unread.map((c) => c.id));
  let runs: Run[] | undefined;
  for (const tab of asked) {
    const change = (await engine.call("activity.states", { id: tab.id }, opts)).at(-1);
    if (change?.machine !== "browser_tab" || change.to !== "asked" || change.actor !== "agent:" + agent)
      continue;
    runs ??= await engine.call("runs.list", { agent_id: agent, limit: 500 }, opts);
    for (const run of runs) {
      if (
        run.workspace_id !== workspace ||
        run.agent_id !== agent ||
        !ids.has(run.conversation_id) ||
        run.created_at > change.at ||
        run.updated_at < change.at
      )
        continue;
      const calls = await engine.call("runs.calls", { id: run.id }, opts);
      if (
        calls.some(
          (c) =>
            c.run_id === run.id &&
            c.name.startsWith("browser.") &&
            c.created_at <= change.at &&
            c.updated_at >= change.at &&
            typeof c.input === "object" &&
            c.input &&
            "tab" in c.input &&
            c.input.tab === tab.id,
        )
      ) {
        found.add(run.conversation_id);
        break;
      }
    }
  }
  return found;
}

/** Only a repeat selection seeks attention. The explicit Latest chat command
 * and switching agents retain their ordinary destination. Never advance a cursor here. */
export async function pickAgentChat(engine: Reader, list: Conversation[], selection: Selection) {
  const { workspace, agent, active, main, beside, signal } = selection;
  const chats = agentConversations(list, workspace, agent);
  const current = chats.find((c) => c.id === main);
  // The list filter can survive a switch to a different agent's chat.
  // A selected agent's filtered list excludes other agents' direct chats.
  if (main && main !== "new" && !current) return chats[0];
  const selected = current?.agent_ids.length === 1 ? current.agent_ids[0] : active;
  if (selected !== agent) return chats[0];

  // A different author's unread reply cannot make a previously read question unseen.
  const unread = chats.filter(
    (c) => c.id !== main && c.id !== beside && c.unread > 0 && c.unread_from_agent === agent,
  );
  const latest = chats.find((c) => c.id !== beside);
  if (!latest && chats.length) return null; // The only chat is already beside the work.
  if (!unread.length) return latest;
  const reply = current && unread[0];
  if (unread.length === 1 && reply) return reply;
  const waiting = unread.some((c) => c.active.some((r) => r.agent_id === agent && r.state === "waiting"));
  const [runs, handoffs] = await Promise.all([
    waiting && selection.canReadRuns
      ? engine.call("runs.list", { agent_id: agent, state: "waiting", limit: 500 }, { workspace, signal })
      : [],
    selection.canReadTabs ? takeovers(engine, unread, selection) : new Set<string>(),
  ]);
  const decision = unread.find((c) => needsDecision(c, agent, runs) || handoffs.has(c.id));
  return decision ?? reply ?? latest;
}
