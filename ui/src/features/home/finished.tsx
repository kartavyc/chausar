import { previews } from "@/kit/privacy";
import type { Run } from "@/engine";
import { t } from "@/i18n";
import { List, Row, Section, StateLabel, Time, cx, useNow, useStore } from "@/kit";
import { useAgents } from "@/features/agents/use-agents";
import { plain } from "@/features/chat/parts";

const DAY = 86_400_000;
/**
 * What came to an end since the last visit, or in the last day when there is nothing new. Work the
 * running plan already shows with its result (`shown`, task ids) stays there: one thing, one place.
 */
export function Finished({
  since,
  recent,
  runs,
  shown = [],
  earning,
}: {
  since: number;
  recent: Set<string>;
  runs: Run[];
  shown?: string[];
  earning?: string | null;
}) {
  const excerpts = useStore(previews, (p) => p.excerpts);
  const { byId } = useAgents();
  const now = useNow();
  const ended = runs.filter(
    (r): r is Run & { ended_at: number } =>
      Boolean(r.ended_at) &&
      r.kind !== "ask" &&
      // Recent chats and the plan already have a way back. Keep failures visible.
      !(
        r.kind === "chat" &&
        r.state === "done" &&
        (r.conversation_id === earning || recent.has(r.conversation_id))
      ) &&
      !r.parent_run_id &&
      !(r.task_id && shown.includes(r.task_id)),
  );
  const fresh = ended.filter((r) => since && r.ended_at > since);
  const list = fresh.length ? fresh : ended.filter((r) => r.ended_at > now - DAY);
  if (!list.length) return null;
  return (
    <Section title={fresh.length ? t("Finished since you left") : t("Finished lately")}>
      <List>
        {list.slice(0, 6).map((r) => {
          const well = r.state === "done";
          const hidden = !excerpts && r.kind === "chat";
          return (
            <Row
              key={r.id}
              title={
                <span className={cx(!well && "text-fg2")}>
                  {hidden ? byId.get(r.agent_id)?.name || t("Chat") : r.title}
                </span>
              }
              sub={
                hidden
                  ? undefined
                  : well
                    ? plain(r.result ?? "") || byId.get(r.agent_id)?.name
                    : r.error?.message || r.stuck
              }
              meta={
                <>
                  {!well && <StateLabel state={r.state} />}
                  <Time at={r.ended_at} className="text-right" />
                </>
              }
              to={"/chat/" + encodeURIComponent(r.conversation_id)}
            />
          );
        })}
      </List>
    </Section>
  );
}
