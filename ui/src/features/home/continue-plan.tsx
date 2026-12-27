import { ArrowRight, Route } from "lucide-react";
import type { Plan, PlanOption } from "@/contracts";
import { useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { sections } from "@/features/plans/words";
import { t, tn } from "@/i18n";
import { store, useNow, useStore } from "@/kit";
import { canOpen } from "@/shell/panel";
import { Link } from "@/shell/router";

export type PlanStep = {
  title: string;
  hint: string;
  action: string;
  to: string;
  source?: string | null;
  ready?: Plan;
  followed?: () => void;
};

// A Monday resets the week's totals, not the owner's review of a result.
// Keep only identifiers, never plan text, task results or login credentials.
const reviewed = store<Record<string, string>>("chausar.first-result", {});

// Resume one real, unfinished decision. Never infer an earning conversation
// from a chat title, a draft, an attachment, or a mention in unrelated work.
function continueOption(options: PlanOption[], ended: number) {
  let last: PlanOption | undefined;
  for (const way of options) {
    if (way.state === "put_aside" || way.updated_at <= ended) continue;
    if (way.state === "chosen") return way;
    if (!last || last.updated_at < way.updated_at) last = way;
  }
  return last;
}

/** Keep all visible copy independent of the actual words saved about the person.
 * Only navigation happens here. The original chat owns its draft and any sends. */
export function usePlanStep(): PlanStep | null {
  const now = useNow();
  const me = useOp("people.me", {}).data;
  const owner = me?.role === "owner";
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const scope = JSON.stringify([server.url, workspace.id, me?.role, me?.device_id]);
  const last = useStore(reviewed, (all) => all[scope]);
  const online = useStatus().state === "online";
  const supported = useHasAll([
    "plans.list",
    "plans.get",
    "options.list",
    "profile.get",
    "conversations.get",
  ]);
  const preview = useHasAll(["plans.preview", "plans.activate"]);
  const enabled = Boolean(owner && online && supported && workspace.state === "active");
  const lines = useOp("plans.list", {}, { enabled });
  const plan = lines.data?.find((p) => p.state !== "ended");
  const exploring = enabled && lines.isSuccess && !plan;
  const options = useOp("options.list", {}, { enabled: exploring });
  const ended = lines.data?.reduce((time, p) => Math.max(time, p.updated_at), 0) ?? 0;
  const way = exploring && options.isSuccess ? continueOption(options.data, ended) : undefined;
  const needsFacts = exploring && options.isSuccess && !way;
  const profile = useOp("profile.get", {}, { enabled: needsFacts });
  // Putting aside the last option or ending a plan closes that path.
  let source = plan ? plan.conversation_id : way?.conversation_id;
  if (needsFacts && profile.isSuccess) {
    let cutoff = options.data.reduce((time, o) => Math.max(time, o.updated_at), ended);
    for (const fact of profile.data.facts) {
      if (fact.origin.kind === "message" && fact.created_at > cutoff) {
        source = fact.origin.conversation_id;
        cutoff = fact.created_at;
      }
    }
  }
  const details = useOp("plans.get", { id: plan?.id ?? "" }, { enabled: enabled && Boolean(plan) });
  const week = useOp("plans.week", {}, { enabled: enabled && plan?.state === "active" });
  const origin = useOp(
    "conversations.get",
    { id: source ?? "" },
    { enabled: enabled && Boolean(source) && (!plan || plan.state === "draft" || plan.state === "ready") },
  );
  if (!enabled || !lines.isSuccess) return null;
  const chat =
    source &&
    origin.isSuccess &&
    origin.data.id === source &&
    origin.data.workspace_id === workspace.id &&
    origin.data.state === "open" &&
    origin.data.kind !== "work"
      ? "/chat/" + encodeURIComponent(source)
      : null;

  if (plan) {
    const p = details.data;
    if (!p || !details.isSuccess || p.id !== plan.id || p.version !== plan.version || p.state !== plan.state)
      return null;
    const page = "/plans/" + encodeURIComponent(plan.id);
    if (
      p.state === "paused" ||
      p.waiting ||
      p.switching?.state === "working" ||
      p.switching?.state === "undoing"
    )
      return null;
    if (p.state === "active") {
      // Never guess that the first listed task is the promised first result.
      const first = p.switching?.steps.find((s) => s.kind === "first_task")?.id;
      if (
        !first ||
        !p.started_at ||
        now - p.started_at > 7 * 86_400_000 ||
        !week.isSuccess ||
        week.data?.plan_id !== p.id ||
        week.data.goals.some((g) => g.notes.length > 0)
      )
        return null;
      const task = week.data.work.find((w) => w.task_id === first);
      if (task?.state !== "done" || !task.result?.trim()) return null;
      const receipt = JSON.stringify([p.id, p.version, first]);
      if (last === receipt) return null;
      return {
        source,
        title: t("Your first result is ready"),
        hint: t("Look through the work before you take it to a customer."),
        action: t("Review result"),
        to: canOpen("task") ? page + "?panel=task:" + encodeURIComponent(first) : page,
        followed: () => reviewed.set((all) => ({ ...all, [scope]: receipt })),
      };
    }
    if (source && origin.isPending) return null;
    const to = chat && canOpen("plan") ? chat + "?panel=plan:" + encodeURIComponent(p.id) : page;
    if (p.state === "ready")
      return {
        source,
        ready: p,
        title: t("Your earning plan is ready to review"),
        hint: t("Check the first task, who will do it and what can start automatically."),
        action: t("Review plan"),
        // Keep the editable plan underneath. The flag only opens a review for
        // this specific version, never an activation or a different plan.
        to: preview
          ? to + (to === page ? "?" : "&") + "reviewPlan=" + encodeURIComponent(p.id + "." + p.version)
          : to,
      };
    const next = p.missing[0];
    return {
      source,
      title: t("Finish your earning plan"),
      hint: next
        ? t("Next section to work on · {section}", { section: t(sections[next]) })
        : t("Check what you’ll offer and who would buy it."),
      action: chat ? t("Continue in chat") : t("Open plan"),
      to,
    };
  }

  if (
    !options.isSuccess ||
    !chat ||
    !source ||
    !origin.data ||
    origin.data.active.length ||
    origin.data.queued
  )
    return null;
  if (way) {
    const to = chat + "?panel=ways:" + encodeURIComponent(source);
    if (way.state === "chosen")
      return {
        source,
        title: t("Turn your choice into a plan"),
        hint: t("Start with your first customer and what they would pay for."),
        action: t("Review choice"),
        to: to + ":" + encodeURIComponent(way.id),
      };
    const count = options.data.filter((o) => o.conversation_id === source && o.state !== "put_aside").length;
    return {
      source,
      title: tn(count, "Review a way to earn", "Compare {n} ways to earn"),
      hint: t("Check who pays, what it costs and which figures are estimates."),
      action: t("See options"),
      to,
    };
  }
  if (!profile.isSuccess) return null;
  return {
    source,
    title: t("Continue finding paid work"),
    hint: profile.data.unknown.includes("time")
      ? t("Think about how much time you can give a first customer.")
      : t("Pick up the conversation about what you can offer and who might pay."),
    action: t("Return to chat"),
    to: chat,
  };
}

export function ContinuePlan({ step }: { step: PlanStep }) {
  return (
    <section className="mb-5" aria-label={t("Your earning plan")}>
      <Link
        to={step.to}
        onClick={(event) => {
          if (
            !step.followed ||
            event.defaultPrevented ||
            event.button !== 0 ||
            event.metaKey ||
            event.ctrlKey ||
            event.shiftKey ||
            event.altKey
          )
            return;
          // Link performs in-window navigation after this handler. A cancelled click
          // or another window must not dismiss the reminder in this one.
          queueMicrotask(() => {
            if (location.pathname + location.search === step.to) step.followed?.();
          });
        }}
        className="group flex items-start gap-3 rounded-xl border border-line bg-surface p-4 transition-colors hover:bg-inner"
      >
        <span className="flex size-9 shrink-0 items-center justify-center rounded-full bg-accent-soft text-accent-text">
          <Route size={18} aria-hidden />
        </span>
        <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-4 gap-y-2">
          <span className="min-w-0 flex-[1_1_16rem]">
            <span className="block font-semibold text-balance">{step.title}</span>
            <span className="mt-1 block text-sm text-fg2">{step.hint}</span>
          </span>
          <span className="inline-flex items-center gap-1.5 text-sm font-medium text-accent-text group-hover:underline">
            {step.action}
            <ArrowRight size={15} aria-hidden />
          </span>
        </span>
      </Link>
    </section>
  );
}
