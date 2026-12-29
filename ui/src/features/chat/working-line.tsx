/** The conversation and its list use the same turn and state. */
import { Clock, ListChecks, WifiOff } from "lucide-react";
import { type Conversation, type Message, type Run, useHas, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Elapsed, IconButton, StateIcon, Working, cx, useNow } from "@/kit";
import { useMay } from "@/shell/role";
import { said } from "@/i18n/said";
import { go } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { useWho } from "@/features/agents/use-agents";
import type { useRunStep } from "./live";
import { agentName } from "@/features/agents/names";
import { ProviderRecovery } from "./provider-recovery";
import { ReplyProgress, useDeviceOffline } from "./provider-silence";
import { providerStatus } from "./provider-status";
import { useHelperGroups, waitingFor } from "./helpers";
import { providerHoldRuns } from "./queue-provider-hold";
import { busy, matchingRun, progress, progressLabel } from "./progress";

const finished = (state: Run["state"]) =>
  state === "done" || state === "stopped" || state === "failed" || state === "over_budget";

export function WorkingLine({
  conversation,
  asleep,
  steps,
  messages,
}: {
  conversation: Conversation;
  asleep: boolean;
  steps: ReturnType<typeof useRunStep>;
  messages?: Message[];
}) {
  const { byId } = useWho();
  const online = useStatus().state === "online";
  const offline = useDeviceOffline();
  const now = useNow();
  const { state, run } = progress(conversation, asleep, byId);
  const hasRun = useHas("runs.get");
  const mayRead = useMay("runs.get") && hasRun;
  const whole = useOp(
    "runs.get",
    { id: run?.id ?? "" },
    { enabled: !!run && mayRead, topics: ["runs", "run_waits"] },
  );
  const record = mayRead && !whole.error && run ? matchingRun(conversation, run, whole.data) : undefined;
  const current = record?.state === run?.state ? record : undefined;
  const held = state === "waiting" ? (current?.waiting ?? []) : [];
  const family = useHelperGroups(
    { scope: "chat", id: conversation.id },
    held.some((w) => w.kind === "task"),
  );
  // The shell owns reconnecting to Chausar. A local engine can still be
  // working without internet, so never report a failed reply from this hint.
  if (!online || conversation.channel_state === "archived") return null;
  const device = offline && !asleep && conversation.state === "open" && conversation.agent_ids.length > 0;
  const warning = device && (
    <span className="inline-flex items-center gap-2 text-sm text-fg2">
      <WifiOff size={16} aria-hidden />
      {t("This device is offline. Check Wi-Fi or mobile data.")}
    </span>
  );
  if (!run && warning)
    return (
      <div role="status" className="mx-auto w-full max-w-[47rem] px-6 pb-2 narrow:px-4">
        {warning}
      </div>
    );
  // Standing already has the explanation and Resume button for a paused chat.
  if (!run || state === "paused" || finished(run.state)) return null;
  // The final run event and the refreshed conversation can arrive in either order.
  const latest = steps.get(run.id);
  const signal =
    mayRead && latest?.run_id === run.id && latest.agent_id === run.agent_id ? latest : undefined;
  if ((record && finished(record.state)) || (signal && finished(signal.state) && !current)) return null;
  const separate = new Set(providerHoldRuns(conversation));
  const others = conversation.active.filter((r) => r !== run && !separate.has(r) && !finished(r.state));
  const name = agentName(byId.get(run.agent_id));
  const step =
    signal && signal.state === state ? signal.step : current?.plan.find((s) => s.state === "active")?.text;
  const ai = held.find((w) => w.kind === "provider" && run.waiting_for.includes(w.title));
  const notice =
    current && ai ? providerStatus(current, ai, byId.get(run.agent_id)?.waiting, now) : undefined;
  const aiNeedsYou = Boolean(ai && ai.until == null);
  const writing =
    state === "working"
      ? messages?.findLast(
          (m) =>
            m.state === "writing" &&
            m.run_id === run.id &&
            m.sender.kind === "agent" &&
            m.sender.agent_id === run.agent_id &&
            m.workspace_id === conversation.workspace_id &&
            m.conversation_id === conversation.id,
        )
      : undefined;
  const observe =
    state === "working" &&
    current &&
    !device &&
    !current.waiting?.length &&
    (!signal || signal.state === "working") &&
    !writing?.parts.some((p) => p.type === "tool" && p.state === "running");
  const forYou =
    aiNeedsYou || held.some((w) => w.kind === "approval" || w.kind === "owner" || w.kind === "connection");
  const line = () => {
    switch (state) {
      case "waiting": {
        if (!held.length) return t("Waiting");
        const visible = held.filter((w) => w.kind === "task" || w.kind === "time");
        const summary = waitingFor(
          run.id,
          visible,
          family?.error ? [] : (family?.data?.groups.flat() ?? []),
          byId,
        );
        return (
          [forYou && !aiNeedsYou && t("Waiting for you"), notice?.text, summary]
            .filter(Boolean)
            .join(" · ") || t("Waiting")
        );
      }
      case "asleep":
        return t("{name} starts when this business is switched on", { name });
      case "agentPaused":
        return t("{name} is paused", { name });
      case "blocked":
        return (
          current?.stuck ||
          (current?.error && said(current.error.message)) ||
          t("{name} needs help to continue", { name })
        );
      case "queued":
        return t("{name} is in line", { name });
      case "checking":
        return t("{name} is checking the result", { name });
      case "working":
        return (step && said(step)) || t("{name} is working", { name });
      default:
        return null;
    }
  };
  return (
    <div
      role="status"
      className="mx-auto flex w-full max-w-[47rem] flex-wrap items-center gap-x-2.5 gap-y-1 px-6 pb-2.5 text-sm text-fg2 narrow:px-4"
    >
      {warning && <div className="basis-full">{warning}</div>}
      {asleep || state === "blocked" || state === "agentPaused" || forYou ? (
        <StateIcon tone="needs" size={17} />
      ) : state === "waiting" || state === "queued" ? (
        <StateIcon tone="quiet" icon={Clock} size={17} />
      ) : (
        <Working size={17} />
      )}
      <span
        className={cx(
          "min-w-0 flex-1 basis-32 wrap-anywhere",
          state === "waiting"
            ? "max-h-[16dvh] overflow-y-auto wrap-anywhere"
            : state !== "blocked" && !observe && "truncate",
        )}
      >
        {(state === "waiting" ||
          (state === "working" && step) ||
          (state === "blocked" && (current?.stuck || current?.error))) && (
          <>
            <bdi className="font-medium">{name}</bdi> ·{" "}
          </>
        )}
        {observe && current ? (
          <ReplyProgress
            key={JSON.stringify([current.workspace_id, current.conversation_id, run.id, run.turn])}
            run={current}
            writing={writing}
          >
            <span className="inline-block max-w-full truncate align-bottom">{line()}</span>
          </ReplyProgress>
        ) : (
          line()
        )}
      </span>
      {notice && ai && (
        <ProviderRecovery
          key={ai.id}
          id={notice.id}
          issue={notice.issue}
          reply={
            notice.issue === "limit" && conversation.kind === "direct" && current?.kind === "chat"
              ? { chat: conversation.id, id: run.id, turn: run.turn }
              : undefined
          }
          chat={{ conversation, team: conversation.agent_ids.flatMap((id) => byId.get(id) ?? []) }}
        />
      )}
      {state === "agentPaused" && (
        <Button size="sm" className="shrink-0" onClick={() => go(`/agents/${run.agent_id}`)}>
          {t("View agent")}
        </Button>
      )}
      {!asleep && busy(run) && current?.started_at != null && (
        <Elapsed since={current.started_at} className="shrink-0 text-sm text-mute" />
      )}
      {mayRead && (
        <IconButton
          size="sm"
          icon={ListChecks}
          label={t("See progress and steps")}
          onClick={() => openPanel("run", run.id)}
        />
      )}
      {!asleep && others.length > 0 && (
        <details className="min-w-0 basis-full">
          <summary className="cursor-pointer text-xs">
            {t("Other work in this chat ({n})", { n: others.length })}
          </summary>
          <ul className="max-h-[18dvh] overflow-y-auto">
            {others.map((other) => {
              const agent = agentName(byId.get(other.agent_id));
              const update = steps.get(other.id);
              const activity =
                mayRead &&
                busy(other) &&
                update?.run_id === other.id &&
                update.agent_id === other.agent_id &&
                update.state === other.state &&
                update.step;
              return (
                <li key={other.id} className="flex items-center gap-2 py-1">
                  <span className="min-w-0 flex-1 wrap-anywhere">
                    <bdi>{agent}</bdi> · {progressLabel(other.state)}
                    {activity && <span className="block text-xs">{said(activity)}</span>}
                  </span>
                  {mayRead && (
                    <IconButton
                      size="sm"
                      icon={ListChecks}
                      label={t("View progress for {agent}", { agent })}
                      onClick={() => openPanel("run", other.id)}
                    />
                  )}
                </li>
              );
            })}
          </ul>
        </details>
      )}
    </div>
  );
}
