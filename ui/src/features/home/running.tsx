import { Square } from "lucide-react";
import { type Run, useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Elapsed, List, Progress, Row, Section, StateLabel, cx } from "@/kit";
import { Face, useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { useCan, useMay } from "@/shell/role";
import { useAsleep } from "@/shell/asleep";
import { busy } from "@/features/chat/progress";

/** Work going on now. Work that waits for the person is already further up. */
export function useCurrentRuns() {
  const can = useCan();
  const ws = useWorkspace().id;
  const runs = useOp(
    "runs.list",
    { open: true, limit: 50 },
    { enabled: can("runs.list"), topics: ["messages", "tasks", "approvals"] },
  );
  const asleep = useAsleep();
  const visible =
    runs.isEnabled && !runs.error
      ? (runs.data ?? []).filter(
          (r) => r.workspace_id === ws && r.kind !== "ask" && (r.state !== "waiting" || away(r)),
        )
      : [];
  const working = visible.filter((r) => !asleep && busy(r));
  const pending = visible.filter((r) => asleep || !busy(r));
  return { runs, working, pending, asleep };
}

export function Running() {
  const { working, pending, asleep } = useCurrentRuns();
  if (!working.length && !pending.length) return null;
  return (
    <>
      {working.length > 0 && <Group title={t("Working now")} runs={working} asleep={false} />}
      {pending.length > 0 && <Group title={t("Unfinished work")} runs={pending} asleep={asleep} />}
    </>
  );
}

function Group({ title, runs, asleep }: { title: string; runs: Run[]; asleep: boolean }) {
  return (
    <Section title={title}>
      <List>
        {runs.map((r) => (
          <Going key={r.id} r={r} asleep={asleep} />
        ))}
      </List>
    </Section>
  );
}

const away = (r: Run) => r.waiting.find((w) => w.kind === "provider" && w.until);
function Going({ r, asleep }: { r: Run; asleep: boolean }) {
  const { byId } = useAgents();
  const stop = useAction("runs.stop");
  const may = useMay("runs.stop");
  const agent = byId.get(r.agent_id);
  const done = r.plan.filter((s) => s.state === "done").length;
  const step = r.plan.find((s) => s.state === "active");
  return (
    <Row
      lead={<Face agent={agent} />}
      title={r.title}
      sub={
        asleep ? (
          t("Business asleep")
        ) : away(r) ? (
          away(r)?.title
        ) : r.plan.length ? (
          <span className="flex items-center gap-2.5">
            <Progress value={done} of={r.plan.length} label={t("Plan")} className="w-20 shrink-0" />
            <span className="truncate">{step?.text ?? agentName(agent)}</span>
          </span>
        ) : (
          agentName(agent)
        )
      }
      meta={
        <>
          {!asleep && r.state !== "working" && !away(r) && <StateLabel state={r.state} />}
          {!asleep && busy(r) && r.started_at && (
            <Elapsed since={r.started_at} className={cx("w-14 text-right")} />
          )}
        </>
      }
      actions={
        may && (
          <Button size="sm" icon={Square} busy={stop.isPending} onClick={() => stop.mutate({ id: r.id })}>
            {t("Stop")}
          </Button>
        )
      }
      to={`/chat/${r.conversation_id}`}
    />
  );
}
