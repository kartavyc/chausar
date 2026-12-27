import { useState } from "react";
import type { Agent, HelperJob, WaitKind } from "@/contracts";
import { type FilePart, type Run, useHas, useOp } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, List, Load, Row, Section, StateLabel, Time, cx } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useMay } from "@/shell/role";
import { Link } from "@/shell/router";
import { AttachmentPreview } from "./apps";
import { useHelperGroups } from "./helpers";
import { FileChip } from "./parts";

export function RunDelegation({ run, agents }: { run: Run; agents: ReadonlyMap<string, Agent> }) {
  const available = useHas("runs.helpers");
  const query = useHelperGroups({ scope: "run", id: run.id }, available);
  const family = query?.data?.groups[0];
  const lead = family?.[0];
  if (query?.error)
    return <p className="my-4 text-sm text-fg2">{t("The delegation history could not be loaded.")}</p>;
  if (!family || !lead || !family.some((job) => job.id === run.id)) return null;
  // The engine returns siblings in creation order, including attempts made after a handoff.
  const children = new Map<string, HelperJob[]>();
  for (const job of family) {
    if (!job.parent_run_id) continue;
    const branch = children.get(job.parent_run_id) ?? [];
    branch.push(job);
    children.set(job.parent_run_id, branch);
  }
  return (
    <Section title={t("Delegation")} className="my-6">
      <ol className="space-y-1">
        <Assignment job={lead} current={run.id} agents={agents} branches={children} />
      </ol>
    </Section>
  );
}

function Assignment({
  job,
  current,
  agents,
  branches,
}: {
  job: HelperJob;
  current: string;
  agents: ReadonlyMap<string, Agent>;
  branches: ReadonlyMap<string, HelperJob[]>;
}) {
  const selected = job.id === current;
  const name = agentName(agents.get(job.agent_id));
  // Non-task run titles can be taken directly from prompts or agent messages.
  const label = job.task_id ? cleanText(job.title) : !job.parent_run_id ? t("Lead") : t("Delegated reply");
  const branch = branches.get(job.id);
  return (
    <li>
      <div className={cx("rounded-md px-2 py-1.5 text-sm", selected && "bg-hover")}>
        {selected ? (
          <span aria-current="true" className="font-medium">
            {name}
          </span>
        ) : (
          <button type="button" onClick={() => openPanel("run", job.id)} className="text-left underline">
            {name}
            {label && <span className="sr-only">{` · ${label}`}</span>}
          </button>
        )}
        <div className="flex flex-wrap gap-x-2 text-xs text-fg2">
          {label && <span className="wrap-anywhere">{label}</span>}
          <StateLabel state={job.state} />
        </div>
      </div>
      {branch && (
        <ol className="ms-2 mt-1 space-y-1 border-s border-line ps-2">
          {branch.map((child) => (
            <Assignment key={child.id} job={child} current={current} agents={agents} branches={branches} />
          ))}
        </ol>
      )}
    </li>
  );
}

export function RunStatusHistory({ id }: { id: string }) {
  const available = useHas("activity.states");
  const may = useMay("activity.states") && available;
  const [open, show] = useState(false);
  const history = useOp("activity.states", { id }, { enabled: may && open, topics: ["runs"] });
  if (!may) return null;
  return (
    <details className="my-3" onToggle={(event) => show(event.currentTarget.open)}>
      <summary className="cursor-pointer py-1 text-sm">{t("Run status history")}</summary>
      {open && (
        <Load query={history}>
          {(changes) => {
            const states = changes.filter((change) => change.entity_id === id && change.machine === "run");
            return states.length ? (
              <List aria-label={t("Run status history")}>
                {states.map((state, i) => (
                  <Row key={i} title={<StateLabel state={state.to} />} meta={<Time at={state.at} clock />} />
                ))}
              </List>
            ) : (
              <p className="text-sm text-mute">{t("No status changes recorded.")}</p>
            );
          }}
        </Load>
      )}
    </details>
  );
}

const chatPath = (id: string) => `/chat/${encodeURIComponent(id)}`;

export function RunWaits({ run }: { run: Run }) {
  const can = useCan();
  if (!run.waiting.length) return null;
  const labels: Record<WaitKind, string> = {
    approval: t("Waiting for approval"),
    connection: t("Waiting for a connection"),
    task: t("Waiting for another task"),
    time: t("Waiting for the scheduled time"),
    owner: t("Waiting for an answer"),
    provider: t("Waiting for AI"),
    routine: t("Waiting for a routine"),
  };
  return (
    <Section title={t("What is holding this up")} className="mb-5">
      <ul className="space-y-1 text-sm text-fg2">
        {run.waiting.map((wait) => {
          const approval = wait.kind === "approval" && /^approval:([\w-]+)$/.exec(wait.key)?.[1];
          return (
            <li key={wait.id} className="flex flex-wrap items-center gap-x-2">
              <span>{labels[wait.kind]}</span>
              {approval && can("approvals.get") && (
                <Button size="sm" onClick={() => openPanel("approval", approval)}>
                  {t("Open approval")}
                </Button>
              )}
              {wait.kind === "time" && wait.until != null && <Time at={wait.until} />}
            </li>
          );
        })}
      </ul>
    </Section>
  );
}

export function RunDelivery({ run }: { run: Run }) {
  const can = useCan();
  const mayRead = useHas("messages.list") && can("messages.list");
  const mayOpen = can("conversations.get");
  const chat = chatPath(run.conversation_id);
  if (run.state === "done" && mayRead)
    return (
      <Section title={t("Delivered")} className="my-6">
        <SavedReply key={run.id} run={run} chat={chat} mayOpen={mayOpen} />
      </Section>
    );
  return mayOpen ? <ChatLink to={chat} label={t("Open chat")} /> : null;
}

function ChatLink({ to, label }: { to: string; label: string }) {
  return (
    <Link className="inline-block py-1 text-sm underline" to={to}>
      {label}
    </Link>
  );
}

function SavedReply({ run, chat, mayOpen }: { run: Run; chat: string; mayOpen: boolean }) {
  const limit = 30;
  const [before, pageBack] = useState<string>();
  const [file, show] = useState<FilePart>();
  const mayPreview = useMay("files.preview");
  const messages = useOp("messages.list", { conversation_id: run.conversation_id, limit, before });
  return (
    <Load query={messages}>
      {(page) => {
        const result = run.result?.trim();
        const reply = page.find((m) => {
          if (
            m.run_id !== run.id ||
            m.workspace_id !== run.workspace_id ||
            m.conversation_id !== run.conversation_id ||
            m.state !== "complete" ||
            m.sender.kind !== "agent" ||
            m.sender.agent_id !== run.agent_id
          )
            return false;
          // A completed turn can precede the final reply when a run is waiting for its helpers.
          const words = m.parts.flatMap((p) => (p.type === "text" ? [p.text.trim()] : []));
          return (
            m.parts.some((p) => p.type === "file") ||
            (result ? words.includes(result) || words.join("\n").trim() === result : words.some(Boolean))
          );
        });
        const oldest = page.at(-1);
        const more = !reply && page.length === limit && oldest && oldest.created_at >= run.created_at;
        const text = reply?.parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).join("\n");
        const files = reply?.parts.filter((p) => p.type === "file") ?? [];
        return (
          <div className="space-y-2">
            {text && <p className="line-clamp-4 whitespace-pre-wrap wrap-anywhere text-sm">{text}</p>}
            {files.map((part) => (
              <div key={`${part.file_id}:${part.version ?? ""}`}>
                {mayPreview && part.version != null && part.version > 0 ? (
                  <FileChip {...part} onOpen={() => show(part)} />
                ) : (
                  <p className="text-sm wrap-anywhere">{part.name}</p>
                )}
              </div>
            ))}
            {!reply && !more && (
              <p className="text-sm text-mute">{t("No saved reply found for this run.")}</p>
            )}
            {more && (
              <Button size="sm" onClick={() => pageBack(oldest.id)}>
                {t("Look for the reply in earlier messages")}
              </Button>
            )}
            {mayOpen && (
              <ChatLink
                to={reply ? `${chat}?message=${encodeURIComponent(reply.id)}` : chat}
                label={reply ? t("Open reply") : t("Open chat")}
              />
            )}
            {file && files.some((p) => p.file_id === file.file_id && p.version === file.version) && (
              <AttachmentPreview file={file} close={() => show(undefined)} />
            )}
          </div>
        );
      }}
    </Load>
  );
}
