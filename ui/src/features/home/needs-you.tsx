import { type FormEvent, useState } from "react";
import { useAction } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Input, Time, date } from "@/kit";
import { ClipboardList, ShieldQuestion } from "lucide-react";
import { openPanel } from "@/shell/panel";
import { taskReview, useTaskTeam } from "@/features/work/review";
import { useResponsiblePeople } from "@/features/work/people";
import { needsActionReview, taskProblem } from "@/features/work/words";
import { Link, go } from "@/shell/router";
import { Face, useAgents } from "@/features/agents/use-agents";
import { WatchedApproval } from "@/features/approvals/watching";
import type { Need } from "./use-needs-you";
import { agentName } from "@/features/agents/names";
import { useCan, useMay } from "@/shell/role";
import { RequiredConnection } from "@/features/connections/required";
import { ownerConnects, useMayConnectAI } from "@/features/ai/where";

/** Each one can be dealt with here. They share one look, so the eye can run down them. */
export function NeedsYou({ list }: { list: Need[] }) {
  const [all, setAll] = useState(false);
  // A new request must not unmount an answer the owner is still typing.
  const [editing, setEditing] = useState(() => new Set<string>());
  const can = useCan();
  if (!list.length) return null;
  // Never let a new question or a kept receipt cover a pending decision.
  // Keep answered cards mounted so the outcome remains visible.
  const pending = list.filter((n) => n.kind === "approval" && n.approval.state === "pending");
  const open = list.filter((n) => n.kind !== "approval" || n.approval.state === "pending");
  const first = pending[0] ?? open[0];
  const collapsed = list.filter(
    (n) => n === first || editing.has(n.key) || (n.kind === "approval" && n.approval.state !== "pending"),
  );
  const more = list.length - collapsed.length;
  return (
    <section aria-label={t("Needs you")} className="mb-5 flex flex-col gap-3 last:mb-0">
      {pending.length > 0 && open.length > 1 && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm font-medium">
          <span className="inline-flex items-center gap-2">
            <ShieldQuestion size={16} aria-hidden />
            {tn(pending.length, "1 approval waiting", "{n} approvals waiting")}
          </span>
          {can("approvals.answer") && (
            <Link to="/approvals" className="text-accent-text hover:underline">
              {t("Review all approvals")}
            </Link>
          )}
        </div>
      )}
      {(all ? list : collapsed).map((n) =>
        n.kind === "approval" ? (
          <WatchedApproval key={n.key} approval={n.approval} />
        ) : n.kind === "wait" ? (
          <Held key={n.key} need={n} keep={() => setEditing((old) => new Set(old).add(n.key))} />
        ) : (
          <Stuck key={n.key} need={n} />
        ),
      )}
      {list.filter((n) => n.kind === "stuck").length > 1 && (
        <Link to="/work?focus=needs_help" className="self-start text-sm text-link hover:underline">
          {t("See all tasks needing help")}
        </Link>
      )}
      {more > 0 && (
        <Button kind="ghost" className="self-start" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? t("Show less") : t("Show {n} more", { n: more })}
        </Button>
      )}
    </section>
  );
}

const card = "flex items-start gap-3 rounded-lg border border-line bg-surface p-4";

/** A question, or an account to connect, that work is standing still for. */
function Held({ need: { run, wait }, keep }: { need: Extract<Need, { kind: "wait" }>; keep: () => void }) {
  const { byId } = useAgents();
  const [text, setText] = useState("");
  const answer = useAction("messages.answer");
  const mayAnswer = useMay("messages.answer");
  const mayConnect = useMayConnectAI();
  const agent = byId.get(run.agent_id);
  const question = wait.key.replace(/^question:/, "");
  // A yes to a plan is given where the whole plan can be read.
  const plan = question.startsWith("pln");
  // Whether something happened is said on its card in the chat, never in words here.
  const inChat = plan || wait.key.startsWith("receipt:");
  const send = (e: FormEvent) => {
    e.preventDefault();
    if (text.trim()) answer.mutate({ id: question, answer: text.trim() });
  };
  return (
    <div className={card}>
      <Face agent={agent} size={32} />
      <div className="min-w-0 flex-1">
        <h3 className="wrap-anywhere font-medium">{wait.title}</h3>
        <p className="mt-0.5 flex gap-1.5 text-sm text-mute">
          {agentName(agent, { always: true })}
          <span aria-hidden>·</span>
          <Time at={wait.created_at} />
        </p>
        {inChat ? (
          <Button kind="primary" className="mt-3" asChild>
            <Link to={`/chat/${run.conversation_id}`}>{t("See the conversation")}</Link>
          </Button>
        ) : wait.kind === "owner" && mayAnswer ? (
          <form onSubmit={send} className="mt-3 flex flex-wrap gap-2">
            <Input
              value={text}
              onChange={(e) => {
                if (!text) keep();
                setText(e.target.value);
              }}
              aria-label={t("Your answer")}
              placeholder={t("Your answer")}
              className="min-w-0 flex-[1_1_12rem]"
            />
            <Button kind="primary" type="submit" busy={answer.isPending} disabled={!text.trim()}>
              {t("Answer")}
            </Button>
            <Button kind="ghost" asChild>
              <Link to={`/chat/${run.conversation_id}`}>{t("See the conversation")}</Link>
            </Button>
          </form>
        ) : wait.kind === "connection" ? (
          <>
            <RequiredConnection target={wait.key.replace(/^connection:/, "")} />
            <Link className="text-sm text-link hover:underline" to={`/chat/${run.conversation_id}`}>
              {t("See the conversation")}
            </Link>
          </>
        ) : wait.kind === "provider" && !mayConnect ? (
          <p className="mt-3 text-fg2">{ownerConnects()}</p>
        ) : (
          <Button
            kind="primary"
            className="mt-3"
            onClick={() => go(wait.kind === "provider" ? "/settings/ai" : `/chat/${run.conversation_id}`)}
          >
            {wait.kind === "provider" ? t("AI settings") : t("See the conversation")}
          </Button>
        )}
      </div>
    </div>
  );
}

function Stuck({ need: { task } }: { need: Extract<Need, { kind: "stuck" }> }) {
  const { current, eligible, source } = useTaskTeam(task);
  const { name } = useResponsiblePeople();
  const key = task.responsibility?.person_key;
  const again = useAction("tasks.handoff");
  const retry = useMay("tasks.handoff") && eligible && !task.waiting_for?.length && !needsActionReview(task);
  const may = useMay("tasks.update");
  return (
    <article className={card}>
      {current ? (
        <Face agent={current} size={32} />
      ) : (
        <span className="grid size-8 shrink-0 place-items-center rounded-full bg-inner text-fg2">
          <ClipboardList size={18} aria-hidden />
        </span>
      )}
      <div className="min-w-0 flex-1 wrap-anywhere">
        <h3 className="font-medium">
          {task.state === "failed"
            ? t("Did not finish: {what}", { what: task.title })
            : t("Stuck: {what}", { what: task.title })}
        </h3>
        <p className="mt-0.5 text-sm text-fg2">
          {[key && t("Responsible · {name}", { name: name(key) }), task.agent_id && agentName(current)]
            .filter(Boolean)
            .join(" · ") || t("Unassigned")}
          {task.due_at != null && (
            <>
              {" "}
              ·{" "}
              <span className={task.overdue ? "font-medium text-fail" : undefined}>
                {t("Due {day}", { day: date(task.due_at) })}
              </span>
            </>
          )}
        </p>
        {task.problem && (
          <p className="mt-2 line-clamp-3 whitespace-pre-wrap text-sm">{taskProblem(task.problem)}</p>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            kind={retry ? "plain" : "primary"}
            disabled={again.isPending}
            onClick={() => openPanel("task", task.id)}
          >
            {may ? t("Review task") : t("View task")}
          </Button>
          {retry && current && (
            <Button
              kind="primary"
              busy={again.isPending}
              onClick={() => again.mutate(taskReview(task, current))}
            >
              {t("Try again")}
            </Button>
          )}
          {source ? (
            <Button asChild kind="ghost">
              <Link to={`/chat/${source}`}>{t("Back to team chat")}</Link>
            </Button>
          ) : (
            task.conversation_id && (
              <Button asChild kind="ghost">
                <Link to={`/chat/${task.conversation_id}`}>{t("See the conversation")}</Link>
              </Button>
            )
          )}
        </div>
      </div>
    </article>
  );
}
