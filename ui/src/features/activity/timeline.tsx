import type { Event } from "@/contracts";
import { useOp, useOperations, useWorkspace } from "@/engine";
import { agentName, cleanName, cleanText } from "@/features/agents/names";
import { heading } from "@/features/approvals/who";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Empty, ErrorNote, List, Load, Row, Section, Status, Time, dayLabel } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan, useRole } from "@/shell/role";
import { by, conversationOf, detail, recordKey, runStep, sentence, worthShowing } from "./words";

const topics = ["devices", "workspaces", "privacy", "agents", "conversations"];
const worthOnly = (list: Event[]) => list.filter(worthShowing);

export function Timeline() {
  const ws = useWorkspace().id;
  const owner = useRole() === "owner";
  const can = useCan();
  const operations = useOperations().data;
  const allowed = (op: string) => !!operations?.has(op) && can(op);
  const events = useOp("activity.list", { limit: 200 }, { select: worthOnly });
  const list = (events.error ? [] : (events.data ?? [])).filter((e) => e.workspace_id === ws);
  // A status transition often carries only an ID. Resolve names in bounded, reader-scoped
  // lists, never with a detail request per event or by reading message bodies.
  const readRuns = allowed("runs.list") && list.some((e) => e.topic === "runs");
  const runs = useOp("runs.list", { limit: 50 }, { enabled: readRuns, topics });
  const readChats = allowed("conversations.list") && list.some((e) => conversationOf(e));
  const chats = useOp("conversations.list", { limit: 50 }, { enabled: readChats, topics });
  const readPeople = allowed("people.list") && list.some((e) => e.actor.startsWith("person:"));
  const me = useOp("people.me", {}, { enabled: readPeople, topics: ["devices", "workspaces"] });
  const people = useOp("people.list", {}, { enabled: readPeople, topics: ["devices", "workspaces"] });
  const readAgents = allowed("agents.list");
  const agents = useOp("agents.list", { include_archived: true }, { enabled: readAgents, topics });
  const byAgent = new Map(
    (readAgents && !agents.error ? (agents.data ?? []) : [])
      .filter((a) => a.workspace_id === ws)
      .map((a) => [a.id, a]),
  );
  const byPerson = new Map(
    (readPeople && !people.error ? (people.data ?? []) : []).map((p) => [
      p.device_id,
      p.linked || (!me.error && p.device_id === me.data?.device_id) ? t("You") : cleanName(p.name),
    ]),
  );
  const byRun = new Map(
    (readRuns && !runs.error ? (runs.data ?? []) : [])
      .filter((r) => r.workspace_id === ws && r.kind !== "ask")
      .map((r) => [r.id, r]),
  );
  const byChat = new Map(
    (readChats && !chats.error ? (chats.data ?? []) : [])
      .filter((c) => c.workspace_id === ws)
      .map((c) => [c.id, c]),
  );
  const who = (e: Event) => by(e.actor, owner, byAgent, byPerson);
  const names = new Map<string, string>();
  const deleted = new Set<string>();
  for (const e of list) {
    const key = recordKey(e);
    if (e.kind === "deleted") deleted.add(key);
    const name = detail(e);
    if (name && !names.has(key)) names.set(key, name);
  }

  const readTasks =
    allowed("tasks.board") && list.some((e) => e.topic === "tasks" && !names.has(recordKey(e)));
  const board = useOp("tasks.board", { focus: "all" }, { enabled: readTasks, topics });
  const byTask = new Map(
    (readTasks && !board.error ? (board.data?.tasks ?? []) : [])
      .filter((task) => task.workspace_id === ws)
      .map((task) => [task.id, cleanText(task.title)]),
  );

  // Only a live read can say a decision is still outstanding.
  const approvalsEnabled = allowed("approvals.list") && allowed("approvals.get") && canOpen("approval");
  const receiptsEnabled = allowed("receipts.list") && allowed("receipts.get") && canOpen("receipt");
  const approvals = useOp("approvals.list", { state: "pending" }, { enabled: approvalsEnabled, topics });
  const receipts = useOp("receipts.list", { state: "uncertain" }, { enabled: receiptsEnabled, topics });
  const pending = (approvalsEnabled && !approvals.error ? (approvals.data ?? []) : []).filter(
    (a) => a.workspace_id === ws && a.state === "pending",
  );
  const unsure = (receiptsEnabled && !receipts.error ? (receipts.data ?? []) : []).filter(
    (r) => r.workspace_id === ws && r.state === "uncertain",
  );
  const decisions = pending.length + unsure.length;
  // Keep the dated history, but give each outstanding decision only one entry point.
  const queued = new Set([...pending.map((a) => a.id), ...unsure.map((r) => r.id)]);

  function history(batch: Event[]) {
    const e = batch[0]!;
    const key = recordKey(e);
    const run = e.topic === "runs" ? byRun.get(e.entity_id) : undefined;
    const chat = byChat.get(conversationOf(e) ?? "");
    const agent = e.topic === "agents" ? byAgent.get(e.entity_id) : undefined;
    const name =
      cleanText(run?.title) ||
      cleanText(chat?.title) ||
      detail(e) ||
      names.get(key) ||
      (e.topic === "tasks" && byTask.get(e.entity_id)) ||
      (agent && agentName(agent));
    const label = sentence(e);
    const actor = who(e);
    const worker =
      run && e.actor !== "agent:" + run.agent_id
        ? agentName(byAgent.get(run.agent_id), { always: true })
        : undefined;
    let step: string | undefined;
    let onOpen: (() => void) | undefined;
    let to: string | undefined;
    if (!deleted.has(key) && !queued.has(e.entity_id) && e.entity_id) {
      if (run && allowed("runs.get") && canOpen("run")) {
        step = runStep(run, allowed("runs.resume"));
        onOpen = () => openPanel("run", run.id);
      } else if (e.topic === "tasks" && allowed("tasks.get") && canOpen("task")) {
        step = t("View task");
        onOpen = () => openPanel("task", e.entity_id);
      } else if (e.topic === "receipts" && receiptsEnabled) {
        step = t("View receipt");
        onOpen = () => openPanel("receipt", e.entity_id);
      } else if (e.topic === "approvals" && approvalsEnabled) {
        step = t("View request");
        onOpen = () => openPanel("approval", e.entity_id);
      } else if (chat && allowed("conversations.get") && allowed("messages.list")) {
        step = t("Open conversation");
        to = "/chat/" + encodeURIComponent(chat.id);
      }
    }
    return (
      <Row
        key={e.seq}
        stack
        onOpen={onOpen}
        to={to}
        title={<bdi className="whitespace-normal wrap-anywhere">{name || label}</bdi>}
        sub={
          <span className="whitespace-normal wrap-anywhere">
            {name && <>{label} · </>}
            <bdi>{actor}</bdi>
            {worker && (
              <>
                {" "}
                · <bdi>{worker}</bdi>
              </>
            )}
          </span>
        }
        meta={
          <>
            <Time at={e.at} clock />
            {step && <span className="text-link">{step}</span>}
          </>
        }
      >
        {batch.length > 1 && (
          <details className="mb-2 text-sm text-fg2">
            <summary className="cursor-pointer rounded-sm">
              {tn(batch.length - 1, "1 earlier update", "{n} earlier updates")}
            </summary>
            <ul className="mt-1 space-y-1 pl-4">
              {batch.slice(1).map((previous) => {
                const subject = detail(previous);
                return (
                  <li key={previous.seq} className="wrap-anywhere">
                    <Time at={previous.at} clock /> · {sentence(previous)} · <bdi>{who(previous)}</bdi>
                    {subject && subject !== name && (
                      <>
                        {" "}
                        · <bdi>{subject}</bdi>
                      </>
                    )}
                  </li>
                );
              })}
            </ul>
          </details>
        )}
      </Row>
    );
  }

  return (
    <>
      {approvalsEnabled && approvals.error && (
        <ErrorNote error={approvals.error} onRetry={() => void approvals.refetch()} />
      )}
      {receiptsEnabled && receipts.error && (
        <ErrorNote error={receipts.error} onRetry={() => void receipts.refetch()} />
      )}
      {decisions > 0 && (
        <Section title={t("Needs a decision")} aside={<span className="nums">{decisions}</span>}>
          <List>
            {unsure.map((r) => (
              <Row
                key={r.id}
                stack
                title={<bdi className="whitespace-normal wrap-anywhere">{said(r.summary)}</bdi>}
                sub={<Time at={r.updated_at} />}
                meta={<Status tone="needs">{t("Check what happened")}</Status>}
                onOpen={() => openPanel("receipt", r.id)}
              />
            ))}
            {pending.map((a) => (
              <Row
                key={a.id}
                stack
                title={<bdi className="whitespace-normal wrap-anywhere">{heading(a)}</bdi>}
                sub={
                  <>
                    {a.actor.kind === "agent" && (
                      <>
                        <bdi>{agentName(byAgent.get(a.actor.agent_id), { always: true })}</bdi> ·{" "}
                      </>
                    )}
                    <Time at={a.created_at} />
                  </>
                }
                meta={<Status tone="needs">{t("Review request")}</Status>}
                onOpen={() => openPanel("approval", a.id)}
              />
            ))}
          </List>
        </Section>
      )}
      {events.error ? (
        <ErrorNote error={events.error} onRetry={() => void events.refetch()} />
      ) : (
        <Load query={events}>
          {() =>
            list.length
              ? [...Map.groupBy(list, (e) => dayLabel(e.at))].map(([day, items]) => (
                  <Section key={day} title={day}>
                    <List>{[...Map.groupBy(items, recordKey).values()].map(history)}</List>
                  </Section>
                ))
              : !decisions && <Empty title={t("Nothing has happened here yet")} />
          }
        </Load>
      )}
    </>
  );
}
