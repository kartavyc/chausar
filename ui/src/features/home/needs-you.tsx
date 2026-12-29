import { type FormEvent, type ReactNode, useState } from "react";
import { useAction, useHas, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Input, Time, date, money, cx } from "@/kit";
import {
  ChevronDown,
  ChevronRight,
  ClipboardList,
  ShieldQuestion,
  type LucideIcon,
  CircleHelp,
  CircleAlert,
  Bell,
  BookOpen,
  MessagesSquare,
  ListChecks,
} from "lucide-react";
import { canOpen, openPanel } from "@/shell/panel";
import { taskReview, useTaskTeam } from "@/features/work/review";
import { useResponsiblePeople } from "@/features/work/people";
import { needsActionReview, taskProblem } from "@/features/work/words";
import { Link, go } from "@/shell/router";
import { Face, useAgents } from "@/features/agents/use-agents";
import { WatchedApproval } from "@/features/approvals/watching";
import type { TaskNeed } from "./attention-tasks";
import type { Need, useNeedsYou } from "./use-needs-you";
import { agentName } from "@/features/agents/names";
import { useCan, useMay } from "@/shell/role";
import { RequiredConnection } from "@/features/connections/required";
import { ownerConnects, useMayConnectAI } from "@/features/ai/where";

import type { Insight, NoticeLine, ThreadRow, WorkflowQuestion } from "@/contracts";
import { heading } from "@/features/approvals/who";
import { QuestionCard } from "@/features/workflows/question";
import { BackgroundTrouble } from "@/features/activity/background";
import { MovedList } from "@/features/connections/moved";
import { SkillProposals } from "@/features/agents/skills";
import { said } from "@/i18n/said";
import { priority, byPriority, type Ranked } from "./priority";
import { Next } from "./next";
import { Notice } from "./notices";
import { ReplyReminders } from "./reply-reminders";

type Row = Ranked & {
  key: string;
  title: string;
  icon: LucideIcon;
  detail: ReactNode;
  meta?: string;
  decided?: boolean;
  overdue?: boolean;
};

function request(n: Need): Row {
  const base = { key: n.key, rank: priority(n), at: -n.at };
  if (n.kind === "approval") {
    const a = n.approval;
    return {
      ...base,
      at: a.expires_at,
      icon: ShieldQuestion,
      title: heading(a),
      meta: a.facts.amount && !a.facts.quoted ? money(a.facts.amount) : undefined,
      decided: a.state !== "pending",
      detail: <WatchedApproval approval={a} />,
    };
  }
  if (n.kind === "wait") return { ...base, icon: CircleHelp, title: n.wait.title, detail: <Held need={n} /> };
  const title =
    n.kind === "overdue"
      ? n.task.title
      : n.task.state === "failed"
        ? t("Did not finish: {what}", { what: n.task.title })
        : t("Stuck: {what}", { what: n.task.title });
  return {
    ...base,
    icon: ClipboardList,
    title,
    overdue: n.task.overdue,
    meta: n.task.overdue ? t("Overdue") : undefined,
    detail: <TaskCard need={n} title={title} />,
  };
}

type Queue = {
  needs: ReturnType<typeof useNeedsYou>;
  suggestions: Insight[];
  notices: NoticeLine[];
  reminders: ThreadRow[];
};

// The workflow form focuses its first field on mount. Only mount a form
// with fields after an explicit request so a new question can't steal typing.
function Workflow({ question }: { question: WorkflowQuestion }) {
  const [show, setShow] = useState(false);
  const answer = useMay("workflows.answer");
  if (answer && (show || !question.fields.length)) return <QuestionCard question={question} titled />;
  return (
    <div className="rounded-lg border border-line bg-surface p-4">
      <p className="text-sm text-wait-strong">{t("{workflow} asks", { workflow: question.title })}</p>
      <p className="mt-1 font-medium whitespace-pre-wrap">{question.question}</p>
      {question.details && <p className="mt-1 text-fg2 whitespace-pre-wrap">{question.details}</p>}
      {answer && (
        <Button className="mt-3" onClick={() => setShow(true)}>
          {t("Review question")}
        </Button>
      )}
    </div>
  );
}

function rowsFor({ needs, suggestions, notices, reminders }: Queue) {
  const rows = needs.list.map(request);
  for (const q of needs.asked) {
    rows.push({
      key: q.id,
      icon: CircleHelp,
      title: q.question,
      rank: 4,
      at: -q.asked_at,
      detail: (
        <section aria-label={t("Questions from workflows")}>
          <Workflow question={q} />
        </section>
      ),
    });
  }
  if (needs.relocated.length)
    rows.push({
      key: "moved",
      icon: CircleAlert,
      title: t("Whose record is it?"),
      rank: 3,
      at: 0,
      meta: String(needs.relocated.length),
      detail: <MovedList />,
    });
  if (needs.stopped)
    rows.push({
      key: "background",
      icon: CircleAlert,
      title: t("Background work that stopped"),
      rank: 4,
      at: 0,
      meta: String(needs.stopped),
      detail: <BackgroundTrouble />,
    });
  if (needs.proposed)
    rows.push({
      key: "skills",
      icon: BookOpen,
      title: t("Skills waiting for you"),
      rank: 5,
      at: 1,
      meta: String(needs.proposed),
      detail: <SkillProposals />,
    });
  if (reminders.length)
    rows.push({
      key: "replies",
      icon: MessagesSquare,
      title: t("Still waiting for a reply"),
      rank: 4,
      at: 1,
      meta: String(reminders.length),
      detail: <ReplyReminders items={reminders} />,
    });
  for (const notice of notices)
    rows.push({
      key: notice.key,
      icon: Bell,
      title: notice.title,
      rank: 4,
      at: -notice.at,
      detail: <Notice item={notice} />,
    });
  for (const [at, i] of suggestions.entries())
    rows.push({
      key: i.id,
      icon: i.state === "review" ? CircleAlert : ListChecks,
      title: said(i.title),
      meta: i.worth ? money(i.worth) : undefined,
      rank: i.state === "review" ? 0 : i.kind === "overdue_invoice" || i.severity === "high" ? 3 : 5,
      at,
      detail: <Next item={i} />,
    });
  return rows.sort(byPriority);
}

export function NeedsYou(props: Queue) {
  const { approvalCount, list, moreTasks, moreOverdue } = props.needs;
  const [all, setAll] = useState(false);
  const [expanded, setExpanded] = useState<string>();
  // Keep the actual form mounted when a higher-priority request arrives.
  const [editing, setEditing] = useState(() => new Set<string>());
  const can = useCan();
  const rows = rowsFor(props);
  if (!rows.length) return null;
  const open = rows.filter((r) => !r.decided);
  const first = open[0];
  const more = open.length > 3;
  // Even when the first three rows are approvals, keep late work in reach.
  const hiddenOverdue = !all && !open.slice(0, 3).some((r) => r.overdue) && open.some((r) => r.overdue);
  const total = props.needs.count + props.suggestions.length + props.notices.length + props.reminders.length;
  const show = (key: string) => setExpanded(expanded === key ? undefined : key);
  return (
    <section aria-label={t("Needs you")} className="mb-5 min-w-0 wrap-anywhere">
      {approvalCount > 0 && (
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-sm font-medium">
          <span className="inline-flex items-center gap-2 text-wait-strong">
            <ShieldQuestion size={16} aria-hidden />
            {tn(approvalCount, "1 approval waiting", "{n} approvals waiting")}
          </span>
          {can("approvals.answer") && (
            <Link to="/approvals" className="rounded py-1 text-fg2 hover:underline">
              {t("Review all approvals")}
            </Link>
          )}
        </div>
      )}
      {rows.map((row, index) => {
        const pinned = row === first || row.decided || editing.has(row.key);
        const full = pinned || expanded === row.key;
        if (index > 2 && !full && !all) return null;
        const Arrow = full ? ChevronDown : ChevronRight;
        return (
          <div key={row.key} className={cx("min-w-0", full ? "mb-2" : "border-b border-line")}>
            {!pinned && (
              <button
                type="button"
                className="flex min-h-9 w-full items-center gap-2 rounded-md px-1.5 py-1.5 text-left text-sm hover:bg-hover touch:min-h-10"
                aria-expanded={full}
                onClick={() => show(row.key)}
              >
                <row.icon size={15} className="shrink-0 text-fg2" aria-hidden />
                <bdi className="min-w-0 flex-1 truncate font-medium">{row.title}</bdi>
                {row.meta && <span className="nums max-w-1/2 text-fg2">{row.meta}</span>}
                <Arrow size={15} className="shrink-0 text-mute" aria-hidden />
              </button>
            )}
            {full && (
              <div
                className="min-w-0 [&>section]:mb-0 narrow:[&_button]:h-auto narrow:[&_button]:min-h-8 narrow:[&_button]:max-w-full narrow:[&_button]:whitespace-normal"
                onChangeCapture={() => {
                  if (!editing.has(row.key)) setEditing((old) => new Set(old).add(row.key));
                }}
              >
                {row.detail}
              </div>
            )}
            {/* Tab continues into the newly revealed rows. */}
            {index === 2 && more && (
              <Button
                className="my-1"
                kind="ghost"
                size="sm"
                aria-expanded={all}
                onClick={() => {
                  setExpanded(undefined);
                  setAll(!all);
                }}
              >
                {all
                  ? t("Show less")
                  : moreTasks || moreOverdue
                    ? t("Show more")
                    : t("Review all ({n})", { n: total })}
              </Button>
            )}
          </div>
        );
      })}
      <div className="mt-1 flex flex-wrap items-center justify-between gap-2 empty:hidden">
        {(moreOverdue || hiddenOverdue) && (
          <Link to="/work?focus=overdue" className="text-sm text-link hover:underline">
            {t("See all overdue tasks")}
          </Link>
        )}
        {(moreTasks || list.filter((n) => n.kind === "stuck").length > 1) && (
          <Link to="/work?focus=needs_help" className="text-sm text-link hover:underline">
            {t("See all tasks needing help")}
          </Link>
        )}
      </div>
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
          <form onSubmit={send} className="mt-3 flex flex-wrap gap-2">
            <Input
              value={text}
              onChange={(e) => {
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

function TaskCard({ need: { task, kind }, title }: { need: TaskNeed; title: string }) {
  const { timezone } = useWorkspace();
  const { current, eligible, source } = useTaskTeam(task);
  const { name } = useResponsiblePeople();
  const key = task.responsibility?.person_key;
  const due = task.due_at == null ? undefined : date(task.due_at, { timeZone: timezone });
  const again = useAction("tasks.handoff");
  const canRead = useMay("tasks.get");
  const linked = useHas("tasks.get") && canRead && canOpen("task");
  const retry =
    useMay("tasks.handoff") &&
    kind === "stuck" &&
    eligible &&
    !task.waiting_for?.length &&
    !needsActionReview(task);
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
        <h3 className="font-medium">{title}</h3>
        <p className="mt-0.5 text-sm text-fg2">
          {[key && t("Responsible · {name}", { name: name(key) }), task.agent_id && agentName(current)]
            .filter(Boolean)
            .join(" · ") || t("Unassigned")}
          {due && (
            <>
              {" "}
              ·{" "}
              <span className={task.overdue ? "font-medium text-fail" : undefined}>
                {task.overdue ? (
                  <>
                    {t("Overdue")} · {due}
                  </>
                ) : (
                  t("Due {day}", { day: due })
                )}
              </span>
            </>
          )}
        </p>
        {task.problem && (
          <p className="mt-2 line-clamp-3 whitespace-pre-wrap text-sm">{taskProblem(task.problem)}</p>
        )}
        <div className="mt-3 flex flex-wrap gap-2 empty:hidden">
          {linked && (
            <Button
              kind={retry ? "plain" : "primary"}
              disabled={again.isPending}
              onClick={() => openPanel("task", task.id)}
            >
              {!may ? t("View task") : kind === "overdue" ? t("Open task") : t("Review task")}
            </Button>
          )}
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
