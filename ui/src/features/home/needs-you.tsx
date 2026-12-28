import { type FormEvent, useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Input, Time, date } from "@/kit";
import { ClipboardList } from "lucide-react";
import { openPanel } from "@/shell/panel";
import { taskReview, useTaskTeam } from "@/features/work/review";
import { useResponsiblePeople } from "@/features/work/people";
import { needsActionReview, taskProblem } from "@/features/work/words";
import { Link, go } from "@/shell/router";
import { Face, useAgents } from "@/features/agents/use-agents";
import { WatchedApproval } from "@/features/approvals/watching";
import type { Need } from "./use-needs-you";
import { agentName } from "@/features/agents/names";
import { useMay } from "@/shell/role";
import { RequiredConnection } from "@/features/connections/required";
import { ownerConnects, useMayConnectAI } from "@/features/ai/where";

const FEW = 1;
/** Each one can be dealt with here. They share one look, so the eye can run down them. */
export function NeedsYou({ list }: { list: Need[] }) {
  const [all, setAll] = useState(false);
  if (!list.length) return null;
  const shown = all ? list : list.slice(0, FEW);
  return (
    <section aria-label={t("Needs you")} className="mb-5 flex flex-col gap-3 last:mb-0">
      {shown.map((n) =>
        n.kind === "approval" ? (
          <WatchedApproval key={n.key} approval={n.approval} />
        ) : n.kind === "wait" ? (
          <Held key={n.key} need={n} />
        ) : (
          <Stuck key={n.key} need={n} />
        ),
      )}
      {list.filter((n) => n.kind === "stuck").length > 1 && (
        <Link to="/work?focus=needs_help" className="self-start text-sm text-link hover:underline">
          {t("See all tasks needing help")}
        </Link>
      )}
      {list.length > shown.length && (
        <Button kind="ghost" className="self-start" onClick={() => setAll(true)}>
          {t("Show {n} more", { n: list.length - shown.length })}
        </Button>
      )}
    </section>
  );
}

const card = "flex items-start gap-3 rounded-lg border border-line bg-surface p-4";

/** A question, or an account to connect, that work is standing still for. */
function Held({ need: { run, wait } }: { need: Extract<Need, { kind: "wait" }> }) {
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
          <form onSubmit={send} className="mt-3 flex gap-2">
            <Input
              value={text}
              onChange={(e) => setText(e.target.value)}
              aria-label={t("Your answer")}
              placeholder={t("Your answer")}
              className="flex-1"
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
