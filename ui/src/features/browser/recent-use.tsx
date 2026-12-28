/**
 * Which tabs an agent used in the last two minutes, so nobody takes one over in the middle of its
 * work. It only ever says that a tab was used: no hint does not mean the tab is free.
 */
import type { Tab, RecentTabUse } from "@/contracts";
import { useHas, useOp, useStatus } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { useNow } from "@/kit/time";

const RECENT = 120_000;
/** An engine on another computer can date a step a little ahead of this clock. */
const AHEAD = 5_000;
const EVERY = 5_000;

export type RecentUse = RecentTabUse;
const REPORT = "browser.recent_use";

export function RecentUseHint({ tab, chat }: { tab: Tab; chat?: string }) {
  const status = useStatus();
  const reported = useHas(REPORT);
  // A person's turn, a request for one and a stopped browser are not an agent at work.
  if (status.state !== "online" || !tab.live || tab.state !== "agent") return null;
  return reported ? <Reported tab={tab.id} chat={chat} /> : <Recorded tab={tab} />;
}

function Reported({ tab, chat }: { tab: string; chat?: string }) {
  const now = useNow(true);
  const uses = useOp(REPORT, chat ? { conversation_id: chat } : {}, {
    topics: ["browser_tabs"],
    every: EVERY,
  });
  if (uses.error) return null;
  const use = uses.data?.find((x) => x.tab === tab);
  if (!use || use.age_ms + Math.max(0, now - uses.dataUpdatedAt) >= RECENT) return null;
  return <Hint agent={use.agent_id} chat={chat ? use.chat : null} />;
}

function Recorded({ tab }: { tab: Tab }) {
  const now = useNow(true);
  // Recording a step stamps the tab, so an older stamp leaves nothing recent to read.
  const fresh = now - tab.updated_at < RECENT;
  const steps = useOp(
    "browser.steps",
    { tab: tab.id },
    { enabled: fresh, every: EVERY, topics: ["browser_tabs", "browser_steps"] },
  );
  if (!fresh || steps.error) return null;
  // The owner's own steps stamp the tab too. Only who and when are read from a step.
  const last = steps.data?.findLast((x) => x.actor.startsWith("agent:"));
  if (!last || now - last.at >= RECENT || last.at - now > AHEAD) return null;
  return <Hint agent={last.actor.slice("agent:".length)} />;
}

/** Names the agent only: never the other chat, the address or what was done. */
function Hint({ agent, chat }: { agent: string; chat?: RecentUse["chat"] }) {
  const { byId } = useAgents();
  const name = { agent: agentName(byId.get(agent), { always: true }) };
  return (
    <span className="block whitespace-normal text-sm text-fg2">
      {chat === "this"
        ? t("{agent} used this tab from this chat in the last 2 minutes", name)
        : chat === "other"
          ? t("{agent} used this tab from another chat in the last 2 minutes", name)
          : t("{agent} used this tab in the last 2 minutes", name)}
    </span>
  );
}
