import { useState } from "react";
import type { Agent, HelperJob } from "@/contracts";
import { type FilePart, type Message, type Run, useHas, useOp } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import {
  Button,
  ErrorNote,
  FileMarkdown,
  List,
  Load,
  Waiting,
  Row,
  Section,
  StateLabel,
  Time,
  cx,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useMay } from "@/shell/role";
import { Link } from "@/shell/router";
import { AttachmentPreview } from "./apps";
import { waitLabel } from "./progress";
import { ProviderWait } from "./provider-wait";
import { ProviderHelpers } from "./provider-help";
import { providerReports } from "./provider-help-source";
import { displayParts } from "./tool-progress";
import { useHelperGroups } from "./helpers";
import { deliveredReply, matchesReply } from "./run-selection";
import { FileChip } from "./parts";
import { recordView } from "./record-view";

export function RunDelegation({ run, agents }: { run: Run; agents: ReadonlyMap<string, Agent> }) {
  const available = useHas("runs.helpers");
  const query = useHelperGroups({ scope: "run", id: run.id }, available);
  const family = query?.data?.groups[0];
  const lead = family?.[0];
  if (query?.error)
    return <ErrorNote className="my-4" error={query.error} onRetry={() => void query.refetch()} />;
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
  const label = job.task_id
    ? cleanText(job.title)
    : !job.parent_run_id
      ? t("Lead agent")
      : t("Delegated reply");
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
      {open &&
        (history.error ? (
          <ErrorNote error={history.error} onRetry={() => void history.refetch()} />
        ) : (
          <Load query={history}>
            {(changes) => {
              const states = changes.filter((change) => change.entity_id === id && change.machine === "run");
              return states.length ? (
                <List aria-label={t("Run status history")}>
                  {states.map((state, i) => (
                    <Row
                      key={i}
                      title={<StateLabel state={state.to} />}
                      meta={<Time at={state.at} clock />}
                    />
                  ))}
                </List>
              ) : (
                <p className="text-sm text-mute">{t("No status changes recorded.")}</p>
              );
            }}
          </Load>
        ))}
    </details>
  );
}

const chatPath = (id: string) => `/chat/${encodeURIComponent(id)}`;

export function RunWaits({ run }: { run: Run }) {
  const can = useCan();
  if (!run.waiting.length) return null;
  return (
    <Section title={t("What is holding this up")} className="mb-5">
      <ul className="space-y-1 text-sm text-fg2">
        {run.waiting.map((wait) => {
          const approval = wait.kind === "approval" && /^approval:([\w-]+)$/.exec(wait.key)?.[1];
          return (
            <li key={wait.id} className="flex flex-wrap items-center gap-x-2">
              {wait.kind === "provider" ? (
                <ProviderWait run={run} wait={wait} />
              ) : (
                <span>{waitLabel(wait.kind)}</span>
              )}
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

// A message menu points to a precise turn. Legacy run links have no message
// id, so only there do we look back through the conversation for delivery.
export function useRunReply(run: Run, selected?: string) {
  const can = useCan();
  const get = useHas("messages.get") && can("messages.get");
  const list = useHas("messages.list") && can("messages.list");
  const exact = !!selected && get;
  const limit = 30;
  const [before, pageBack] = useState<string>();
  const single = useOp(
    "messages.get",
    { id: selected ?? "" },
    {
      enabled: exact,
      topics: ["devices", "workspaces", "conversations"],
    },
  );
  const paged = !exact && list && (!!selected || run.state === "done");
  const messages = useOp(
    "messages.list",
    { conversation_id: run.conversation_id, limit, before },
    {
      enabled: paged,
      topics: ["devices", "workspaces", "conversations"],
    },
  );
  const query = exact ? single : messages;
  const page = paged && !messages.error ? messages.data : undefined;
  const target = exact && !single.error ? single.data : page?.find((m) => m.id === selected);
  const reply = selected
    ? target?.id === selected && matchesReply(run, target)
      ? target
      : undefined
    : deliveredReply(run, page ?? []);
  const oldest = page?.at(-1);
  const more =
    !reply &&
    page?.length === limit &&
    oldest &&
    oldest.created_at >= run.created_at &&
    oldest.id !== before &&
    oldest.conversation_id === run.conversation_id &&
    oldest.workspace_id === run.workspace_id;
  return {
    reply,
    mayOpen: can("conversations.get"),
    available: exact || paged,
    error: (exact || paged) && query.error,
    retry: () => void query.refetch(),
    pending: (exact || paged) && query.isPending,
    more: more ? () => pageBack(oldest.id) : undefined,
  };
}

type RecordReply = ReturnType<typeof useRunReply>;

export function RunDelivery({ run, record, selected }: { run: Run; record: RecordReply; selected?: string }) {
  const { reply, mayOpen, available, error, retry, pending, more } = record;
  const chat = chatPath(run.conversation_id);
  const link = mayOpen && (
    <Link
      className="inline-block py-1 text-sm underline"
      to={reply ? chat + "?message=" + encodeURIComponent(reply.id) : chat}
    >
      {reply ? t("Open reply") : t("Open chat")}
    </Link>
  );
  if (!available && !selected) return link;
  return (
    <Section title={selected ? t("Selected reply") : t("Delivered")} className="my-5">
      {error ? (
        <ErrorNote error={error} onRetry={retry} />
      ) : pending ? (
        <Waiting rows={1} />
      ) : reply ? (
        <SavedReply key={reply.id} reply={reply} />
      ) : more ? (
        <Button size="sm" onClick={more}>
          {t("Look for the reply in earlier messages")}
        </Button>
      ) : (
        <p role="status" className="text-sm text-fg2">
          {selected
            ? t("This reply is unavailable. Open the chat to choose another reply.")
            : t("No saved reply found for this run.")}
        </p>
      )}
      {link}
    </Section>
  );
}

function SavedReply({ reply }: { reply: Message }) {
  const [file, show] = useState<FilePart>();
  const mayPreview = useMay("files.preview");
  const helpers = displayParts(
    providerReports(reply.parts).map((r) => r.step),
    false,
  ).filter((p) => p.type === "tool");
  const text = reply.parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).join("\n");
  const files = reply.parts.filter((p) => p.type === "file");
  const views = reply.parts.flatMap((p) => (p.type === "view" ? [recordView(p.spec)] : [])).filter(Boolean);
  return (
    <div className="min-w-0 space-y-2">
      {(text || views.length > 0) && (
        <div
          className="max-h-[min(18rem,35dvh)] space-y-2 overflow-auto overscroll-contain pe-1 text-sm"
          tabIndex={0}
        >
          {text && <FileMarkdown text={text} />}
          {views.map((view, i) => (
            <p className="whitespace-pre-wrap wrap-anywhere" key={i}>
              {view}
            </p>
          ))}
        </div>
      )}
      {helpers.length > 0 && (
        <section>
          <h3 className="text-sm font-medium">{t("Provider helpers")}</h3>
          <ProviderHelpers steps={helpers} />
        </section>
      )}
      {!text && !views.length && !files.length && !helpers.length && (
        <p className="text-sm text-fg2">{t("Card content omitted")}</p>
      )}
      {files.map((part, index) => (
        <div key={index}>
          {mayPreview && part.version != null && part.version > 0 ? (
            <FileChip {...part} onOpen={() => show(part)} />
          ) : (
            <p className="text-sm wrap-anywhere">{part.name}</p>
          )}
        </div>
      ))}
      {mayPreview && file && files.some((p) => p.file_id === file.file_id && p.version === file.version) && (
        <AttachmentPreview file={file} close={() => show(undefined)} />
      )}
    </div>
  );
}
