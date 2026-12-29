/** The conversation and its list use the same turn and state. */
import { Clock, ListChecks } from "lucide-react";
import { type Conversation, type Run, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Elapsed, IconButton, StateIcon, Working, cx } from "@/kit";
import { useMay } from "@/shell/role";
import { said } from "@/i18n/said";
import { go } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { useWho } from "@/features/agents/use-agents";
import type { useRunStep } from "./live";
import { agentName, cleanText } from "@/features/agents/names";
import { ownerConnects, useMayConnectAI } from "@/features/ai/where";
import { useHelperGroups, waitingFor } from "./helpers";
import { busy, progress } from "./progress";

const finished = (state: Run["state"]) =>
  state === "done" || state === "stopped" || state === "failed" || state === "over_budget";

export function WorkingLine({
  conversation,
  asleep,
  steps,
}: {
  conversation: Conversation;
  asleep: boolean;
  steps: ReturnType<typeof useRunStep>;
}) {
  const { byId } = useWho();
  const mayConnect = useMayConnectAI();
  const { state, run } = progress(conversation, asleep, byId);
  const mayRead = useMay("runs.get");
  const whole = useOp("runs.get", { id: run?.id ?? "" }, { enabled: !!run && mayRead });
  const record =
    mayRead &&
    !whole.error &&
    run &&
    whole.data &&
    whole.data.id === run.id &&
    whole.data.workspace_id === conversation.workspace_id &&
    whole.data.conversation_id === conversation.id &&
    whole.data.agent_id === run.agent_id &&
    whole.data.turn === run.turn
      ? whole.data
      : undefined;
  const current = record?.state === run?.state ? record : undefined;
  const held = state === "waiting" ? (current?.waiting ?? []) : [];
  const family = useHelperGroups(
    { scope: "chat", id: conversation.id },
    held.some((w) => w.kind === "task"),
  );
  // Standing already has the explanation and Resume button for a paused chat.
  if (!run || state === "paused" || finished(run.state)) return null;
  // The final run event and the refreshed conversation can arrive in either order.
  const latest = steps.get(run.id);
  const signal = latest?.run_id === run.id && latest.agent_id === run.agent_id ? latest : undefined;
  if ((record && finished(record.state)) || (signal && finished(signal.state) && !current)) return null;
  const others = conversation.active.filter((r) => r !== run && busy(r)).length;
  const name = agentName(byId.get(run.agent_id));
  const step =
    signal && signal.state === state ? signal.step : current?.plan.find((s) => s.state === "active")?.text;
  const ai = held.find((w) => w.kind === "provider");
  const aiNeedsYou = Boolean(ai && !ai.until);
  const forYou =
    aiNeedsYou || held.some((w) => w.kind === "approval" || w.kind === "owner" || w.kind === "connection");
  const line = () => {
    switch (state) {
      case "waiting": {
        if (!held.length) return run.waiting_for.map(cleanText).join(" · ") || t("Waiting");
        const visible = held.filter((w) => w.kind === "task" || w.kind === "time" || w.kind === "provider");
        const summary = waitingFor(run.id, visible, family?.data?.groups.flat() ?? [], byId);
        return (
          [forYou && !aiNeedsYou && t("Waiting for you"), summary].filter(Boolean).join(" · ") || t("Waiting")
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
            : state !== "blocked" && "truncate",
        )}
      >
        {line()}
        {!asleep && others > 0 && <span className="text-mute"> {t("and {n} more", { n: others })}</span>}
      </span>
      {ai && !mayConnect && <span className="ml-auto max-w-full text-mute">{ownerConnects()}</span>}
      {ai && mayConnect && (
        <Button size="sm" className="ml-auto shrink-0" onClick={() => go("/settings/ai")}>
          {aiNeedsYou ? t("Fix it") : t("Use another AI")}
        </Button>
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
    </div>
  );
}
