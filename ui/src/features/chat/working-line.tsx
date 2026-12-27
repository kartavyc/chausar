/** The conversation and its list use the same turn and state. */
import { Clock, ListChecks } from "lucide-react";
import { type Conversation, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Elapsed, IconButton, Spinner, StateIcon, Working, cx } from "@/kit";
import { go } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { useWho } from "@/features/agents/use-agents";
import type { useRunStep } from "./live";
import { agentName, cleanText } from "@/features/agents/names";
import { ownerConnects, useMayConnectAI } from "@/features/ai/where";
import { useHelperGroups, waitingFor } from "./helpers";
import { busy, progress } from "./progress";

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
  const whole = useOp("runs.get", { id: run?.id ?? "" }, { enabled: Boolean(run) });
  const held = state === "waiting" ? (whole.data?.waiting ?? []) : [];
  const family = useHelperGroups(
    { scope: "chat", id: conversation.id },
    held.some((w) => w.kind === "task"),
  );
  // Standing already has the explanation and Resume button for a paused chat.
  if (!run || state === "paused") return null;
  const others = conversation.active.filter((r) => r !== run && busy(r)).length;
  const name = agentName(byId.get(run.agent_id));
  const step = steps.get(run.id)?.step ?? whole.data?.plan.find((s) => s.state === "active")?.text;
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
          whole.data?.stuck || whole.data?.error?.message || t("{name} needs help to continue", { name })
        );
      case "queued":
        return t("{name} is in line", { name });
      case "checking":
        return t("{name} is checking the result", { name });
      default:
        return step || t("{name} is working", { name });
    }
  };
  return (
    <div
      role="status"
      className="mx-auto flex w-full max-w-[47rem] items-center gap-2.5 px-6 pb-2.5 text-fg2 narrow:px-4"
    >
      {asleep || state === "blocked" || state === "agentPaused" || forYou ? (
        <StateIcon tone="needs" size={17} />
      ) : state === "waiting" ? (
        <StateIcon tone="quiet" icon={Clock} size={17} />
      ) : state === "queued" ? (
        <Spinner size={17} className="text-mute" />
      ) : (
        <Working size={17} />
      )}
      <span
        className={cx(
          "min-w-0 flex-1",
          state === "waiting"
            ? "max-h-[16dvh] overflow-y-auto wrap-anywhere"
            : state !== "blocked" && "truncate",
        )}
      >
        {line()}
        {!asleep && others > 0 && <span className="text-mute"> {t("and {n} more", { n: others })}</span>}
      </span>
      {ai && !mayConnect && <span className="ml-auto shrink-0 text-mute">{ownerConnects()}</span>}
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
      {!asleep && busy(run) && whole.data?.started_at && (
        <Elapsed since={whole.data.started_at} className="shrink-0 text-sm text-mute" />
      )}
      <IconButton
        size="sm"
        icon={ListChecks}
        label={t("See progress and steps")}
        onClick={() => openPanel("run", run.id)}
      />
    </div>
  );
}
