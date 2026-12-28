import { historyLabel } from "./history-label";
/** One message's content, part by part. Everything unusual is a component of ours, never markup. */
import { ArrowUpRight, File as FileIcon, FileImage, FileSpreadsheet, FileText } from "lucide-react";
import { Fragment, type FormEvent, useId, useRef, useState } from "react";
import {
  type CardKind,
  type FilePart,
  type Message,
  type Part,
  type QuestionPart,
  asError,
  useAction,
  useFiles,
  useHas,
  useHasAll,
} from "@/engine";
import { t } from "@/i18n";
import { MarkdownWebLinks } from "@/kit/markdown";
import { Suggestion } from "@/features/market/suggestion";
import { RequiredConnection, requested } from "@/features/connections/required";
import { said } from "@/i18n/said";
import {
  Button,
  Checkbox,
  ErrorNote,
  FileMarkdown,
  Input,
  Markdown,
  bytes,
  confirm,
  cx,
  toastError,
  useStore,
} from "@/kit";
import { previews } from "@/kit/privacy";
import { Picture } from "@/kit/view";
import { ChatApp, Explore, AttachmentPreview } from "./apps";
import { canOpen, openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { ChartOrigin, VisualReply } from "./visual-reply";
import { ApprovalById } from "@/features/approvals/by-id";
import { Attached, drawn } from "./attached";
import { cardWords } from "./card-words";
import { RoutineCard } from "./routine-card";
import { SideResult, isSideResult } from "./side-result";
import { Plan, type Step, Steps, ToolActivity } from "./steps";
import { activityTools, isActivityTool } from "./tool-progress";
import { ChatTasks } from "../t3-code/card";
import { ToolTable } from "./tool-table";
import { PaidOrder } from "./paid-media";
import { useWho } from "@/features/agents/use-agents";
import { useMay, useOwner } from "@/shell/role";
import { LocalFileRequest } from "./local-file-request";
import { renderChatWebLink } from "./web-link";
import { RoomDigest } from "./room-digest";
import { FirstTaskQuestion } from "./first-task-question";
import { QuestionReaction } from "./question-reaction";
import { grokProgress, GrokMediaResult, isGrokMedia } from "./grok-tool";

type Block =
  { kind: "steps"; steps: Step[] } | { kind: "files"; files: FilePart[] } | { kind: "one"; part: Part };

/** Neighbouring steps become one line, neighbouring files one row. */
export function blocksOf(parts: Part[]): Block[] {
  const out: Block[] = [];
  // Repeated calls can refer to the very same pending decision. Keep its
  // first card in this reply, never combine decisions across replies or
  // infer a shared account from a service name alone.
  const shown = new Set<string>();
  // The card asks; a step that says it is waiting for the card's answer adds nothing.
  const asks = parts.some((p) => p.type === "card" && (p.kind === "approval" || p.kind === "connection"));
  for (const p of parts) {
    if (
      p.type === "card" &&
      typeof p.id === "string" &&
      p.id &&
      (p.kind === "approval" || (p.kind === "connection" && requested(p.id)?.account))
    ) {
      const key = p.kind + ":" + p.id;
      if (shown.has(key)) continue;
      shown.add(key);
    }
    if (asks && p.type === "tool" && p.state === "waiting") continue;
    const last = out.at(-1);
    if (p.type === "tool" || p.type === "thinking") {
      if (last?.kind === "steps") last.steps.push(p);
      else out.push({ kind: "steps", steps: [p] });
    } else if (p.type === "file") {
      if (last?.kind === "files") last.files.push(p);
      else out.push({ kind: "files", files: [p] });
    } else if (p.type !== "text" || p.text.trim()) out.push({ kind: "one", part: p });
  }
  return out;
}
export const textOf = (parts: Part[]): string =>
  parts
    .flatMap((p) =>
      p.type === "text" || p.type === "team_post"
        ? [p.text]
        : p.type === "imported_turn"
          ? [historyLabel(p.source, p.speaker) + " · " + p.text]
          : [],
    )
    .join("\n\n");

export function isReviewSuggestion(part: Part) {
  return part.type === "automated_update" && part.sender_name === "Follow-up suggestion";
}

/** Markdown as one plain line, for lists. */
export const plain = (text: string): string =>
  text
    .replace(/^\s*(#{1,6}|[-*>]|\d+\.)\s+/gm, "")
    .replace(/[*_`~]+|!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\s+/g, " ")
    .trim();

export function Parts({
  parts,
  visual = false,
  messageId,
  authored,
  requestingChat,
  firstTaskAgent,
  reactionScope,
  showSteps = false,
  activityMessage,
}: {
  parts: Part[];
  visual?: boolean;
  messageId?: string;
  authored?: Message;
  requestingChat?: string;
  firstTaskAgent?: string;
  reactionScope?: string;
  showSteps?: boolean;
  activityMessage?: Message;
}) {
  const blocks = blocksOf(parts);
  const activity = activityMessage
    ? activityTools(blocks.flatMap((block) => (block.kind === "steps" ? block.steps : [])))
    : [];
  const firstActivity = activity.length
    ? blocks.findIndex((block) => block.kind === "steps" && block.steps.some(isActivityTool))
    : -1;
  const rendered = blocks.map((b, i) => {
    const part = b.kind === "one" ? b.part : null;
    if (part?.type === "room_digest") {
      return messageId ? <RoomDigest key={i} id={messageId} part={part} /> : null;
    }
    if (part?.type === "automated_update") {
      const review = "attention" in part && part.attention === "review";
      const suggestion = !review && visual && isReviewSuggestion(part);
      return (
        <div key={i} className={cx("space-y-1", review && "border-l-2 border-accent pl-3")}>
          {review && <p className="text-sm font-medium text-accent-strong">{t("Flagged for review")}</p>}
          <p className="text-xs font-medium text-fg2">
            {suggestion ? (
              t("Follow-up suggestion")
            ) : (
              <>
                {t("Automated update")} · <bdi>{part.sender_name}</bdi>
              </>
            )}
          </p>
          <p data-find-text="" dir="auto" className="text-read whitespace-pre-wrap wrap-anywhere">
            {part.text}
          </p>
        </div>
      );
    }
    return b.kind === "steps" ? (
      <Fragment key={i}>
        {i === firstActivity && activityMessage && (
          <ToolActivity message={activityMessage} tools={activity} expanded={showSteps} />
        )}
        <Steps
          steps={b.steps}
          expanded={showSteps}
          separateTools={firstActivity >= 0}
          source={
            messageId && requestingChat
              ? (step) => ({ chat: requestingChat, message: messageId, index: parts.indexOf(step) })
              : undefined
          }
        />
        {visual &&
          messageId &&
          b.steps.map(
            (step) =>
              step.type === "tool" &&
              (isGrokMedia(step.name) ? (
                <GrokMediaResult key={step.call} step={step} />
              ) : (
                step.name.startsWith("mcp.") && <ToolTable key={step.call} step={step} />
              )),
          )}
      </Fragment>
    ) : b.kind === "files" ? (
      <Files key={i} files={b.files} parts={parts} authored={authored} />
    ) : isSideResult(b.part) ? (
      messageId ? (
        <SideResult key={i} id={messageId} />
      ) : null
    ) : b.part.type === "card" && b.part.kind === "package" ? (
      visual && messageId && typeof b.part.id === "string" ? (
        <Suggestion key={i} reference={b.part.id} message={messageId} />
      ) : null
    ) : b.part.type === "question" && b.part.id.startsWith("lfr_") ? (
      requestingChat && messageId ? (
        <LocalFileRequest key={b.part.id} part={b.part} chat={requestingChat} message={messageId} />
      ) : null
    ) : b.part.type === "question" && b.part.id.startsWith("first_task:") ? (
      <FirstTaskQuestion
        key={b.part.id}
        part={b.part}
        conversation={requestingChat}
        message={messageId}
        agent={firstTaskAgent}
      />
    ) : b.part.type === "question" ? (
      <Question key={b.part.id} part={b.part} reactionScope={reactionScope} />
    ) : (
      <One
        key={i}
        part={b.part}
        visual={visual}
        source={
          visual && messageId && (b.part.type === "view" || b.part.type === "text")
            ? { message_id: messageId, part: parts.indexOf(b.part) }
            : undefined
        }
      />
    );
  });
  return (
    <MarkdownWebLinks value={renderChatWebLink}>
      {rendered}
      {visual && activityMessage && <ChatTasks message={activityMessage} />}
    </MarkdownWebLinks>
  );
}

function One({
  part: p,
  visual,
  source,
}: {
  part: Part;
  visual: boolean;
  source?: import("../dashboards/pin").Source;
}) {
  switch (p.type) {
    case "team_post": {
      const files: FilePart[] = (p.attachments ?? []).map((file) => ({ ...file, type: "file" }));
      return (
        <>
          {p.text && (
            <p data-find-text="" dir="auto" className="text-read whitespace-pre-wrap wrap-anywhere">
              {p.text}
            </p>
          )}
          {files.length > 0 && <Files files={files} parts={files} />}
        </>
      );
    }
    case "imported_turn":
      return (
        <blockquote className="my-1 rounded-md border-l-2 border-line-strong bg-inner px-3 py-2">
          <p className="mb-1 text-xs font-medium text-fg2">{historyLabel(p.source, p.speaker)}</p>
          <p data-find-text="" dir="auto" className="text-sm whitespace-pre-wrap wrap-anywhere">
            {p.text}
          </p>
        </blockquote>
      );
    case "web_excerpt":
      return (
        <blockquote
          dir="auto"
          className="my-2 max-h-52 overflow-auto border-l-2 border-line-strong pl-3 text-sm whitespace-pre-wrap break-words text-fg2"
        >
          {p.text}
        </blockquote>
      );
    case "text":
      return (
        <ChartOrigin value={source}>
          <div data-find-text="">
            <Markdown
              text={p.text}
              preview={visual ? VisualReply : undefined}
              className="text-read chat-prose"
            />
          </div>
        </ChartOrigin>
      );
    case "plan":
      return <Plan steps={p.steps} />;
    case "view":
      return <ChatApp spec={p.spec} source={source} />;
    case "card":
      // A card that names nothing is left out, not allowed to take the conversation down with it.
      return typeof p.id === "string" && p.id ? <Card kind={p.kind} id={p.id} /> : null;
    case "note":
      return (
        <p className="my-2 border-l-2 border-line-strong pl-3 text-fg2">
          {grokProgress(p.text) ?? said(p.text)}
        </p>
      );
    case "paid_media":
      return <PaidOrder media={p.media} />;
    case "error":
      return <Trouble error={p.error} />;
    default:
      return null;
  }
}

function Card({ kind, id }: { kind: CardKind; id: string }) {
  if (kind === "connection") return <RequiredConnection target={id} />;
  if (kind === "routine") return <RoutineCard id={id} />;
  if (kind === "approval")
    return (
      <div className="my-3">
        <ApprovalById id={id} said />
      </div>
    );
  if (drawn.includes(kind)) return <Attached kind={kind} id={id} />;
  if (!canOpen(kind)) return null;
  return (
    <button
      type="button"
      onClick={() => openPanel(kind, id)}
      className="my-2 flex items-center gap-2 rounded-md border border-line-strong bg-surface px-3 py-2 font-medium hover:bg-hover"
    >
      {t("Open the {thing}", { thing: t(cardWords[kind]).toLowerCase() })}
      <ArrowUpRight size={15} className="text-mute" aria-hidden />
    </button>
  );
}

function Trouble({ error }: { error: Extract<Part, { type: "error" }>["error"] }) {
  const data = (error.data ?? {}) as {
    connector?: string;
    connection_id?: string;
    provider?: string;
    review_run?: unknown;
  };
  const run = typeof data.review_run === "string" ? data.review_run : undefined;
  const mayOpen = useMay("runs.get");
  return (
    <ErrorNote
      className="my-3"
      error={error}
      action={
        run && mayOpen ? (
          <Button size="sm" onClick={() => openPanel("run", run)}>
            {t("Open run")}
          </Button>
        ) : typeof data.connector === "string" ? (
          <RequiredConnection
            target={data.connection_id ? [data.connector, data.connection_id].join(":") : data.connector}
          />
        ) : data.provider !== undefined || error.code === "missing" ? (
          <Button size="sm" onClick={() => go("/settings/ai")}>
            {t("AI settings")}
          </Button>
        ) : undefined
      }
    />
  );
}

/** A question can also be answered by the agent that requested delegated work. */
function Question({ part: q, reactionScope }: { part: QuestionPart; reactionScope?: string }) {
  const { actor } = useWho();
  const options = q.options ?? [];
  const answer = useAction("messages.answer");
  // A plan is put by the engine itself, and only the owner's yes starts the work.
  const plan = q.id.startsWith("pln");
  const ordinary = q.id.startsWith("qst_");
  const heading = useId();
  // Review this question's snapshot, even if the live plan has since changed.
  const planLines = plan
    ? q.text
        .split("\n")
        .slice(1)
        .filter((line) => /^\d+\. /.test(line))
    : [];
  const owner = useOwner();
  const may = useMay("messages.answer") && (!plan || owner === true);
  const hasAnswer = useHas("messages.answer");
  const [picked, setPicked] = useState<string[]>([]);
  const [own, setOwn] = useState("");
  const sending = useRef(false);
  const done = q.answer ?? (answer.isSuccess ? answer.variables.answer : null);
  const send = async (text: string) => {
    if (!may || done !== null || q.gone || sending.current) return;
    sending.current = true;
    try {
      await answer.mutateAsync({ id: q.id, answer: text });
    } catch {
      // The usual answer action reports the engine's error.
    } finally {
      sending.current = false;
    }
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const all = [...picked, own.trim()].filter(Boolean);
    if (all.length) void send(all.join(", "));
  };
  return (
    <div
      role={plan || ordinary ? "region" : undefined}
      aria-labelledby={plan || ordinary ? heading : undefined}
      data-chat-question={ordinary ? q.id : undefined}
      tabIndex={ordinary ? -1 : undefined}
      className={cx(
        "my-3 rounded-lg border bg-surface p-4",
        done === null && !q.gone ? "border-line-strong" : "border-line",
      )}
    >
      {plan ? (
        <>
          <p id={heading} className="font-semibold">
            {t("Start with this plan?")}
          </p>
          <ol className="my-2 list-decimal space-y-1.5 ps-5 text-fg2 marker:text-mute">
            {planLines.map((line) => (
              <li key={line}>
                <FileMarkdown text={line.replace(/^\d+\. /, "")} />
              </li>
            ))}
          </ol>
          <details className="text-sm text-fg2">
            <summary className="w-fit cursor-pointer">{t("Show source")}</summary>
            <p className="mt-1 whitespace-pre-wrap wrap-anywhere">{planLines.join("\n")}</p>
          </details>
          <p className="mt-1 text-sm text-mute">
            {t("After your yes it may do anything it is allowed to do, not only these steps.")}
          </p>
        </>
      ) : (
        <p id={ordinary ? heading : undefined} dir="auto" className="font-semibold">
          {q.text}
        </p>
      )}
      {done !== null ? (
        <p className="mt-1 text-fg2">
          {q.answered_by?.kind === "agent" && (
            <span className="font-medium">{actor(q.answered_by, { asking: true })} · </span>
          )}
          {plan ? t(done) : done}
        </p>
      ) : q.gone ? (
        // Taken back by the engine: another plan came, or none is needed. It answers no yes now.
        <p className="mt-1 text-fg2">{said(q.gone)}</p>
      ) : !may ? (
        <p className="mt-1 text-sm text-mute">
          {plan
            ? t("Waiting for the owner's yes to this plan.")
            : t("Waiting for an answer from someone who works here.")}
        </p>
      ) : (
        <form onSubmit={submit} className="mt-3 flex flex-col gap-3">
          {options.length > 0 && (
            <div className={cx("flex gap-2", q.multiple ? "flex-col" : "flex-wrap")}>
              {options.map((o) =>
                q.multiple ? (
                  <Checkbox
                    key={o}
                    label={o}
                    checked={picked.includes(o)}
                    disabled={answer.isPending}
                    onChange={(on) => setPicked((l) => (on ? [...l, o] : l.filter((x) => x !== o)))}
                  />
                ) : (
                  <Button key={o} disabled={answer.isPending} onClick={() => void send(o)}>
                    {plan ? t(o) : o}
                  </Button>
                ),
              )}
            </div>
          )}
          <div className="flex gap-2">
            <Input
              value={own}
              disabled={answer.isPending}
              onChange={(e) => setOwn(e.target.value)}
              aria-label={t("Your answer")}
              placeholder={
                plan
                  ? t("Or say what to change")
                  : options.length
                    ? t("Or say it your way")
                    : t("Your answer")
              }
            />
            <Button type="submit" kind="primary" busy={answer.isPending} disabled={answer.isPending}>
              {t("Answer")}
            </Button>
          </div>
          {hasAnswer && reactionScope && ordinary && (
            <QuestionReaction
              key={JSON.stringify([reactionScope, q.id, q.text, q.options, q.multiple])}
              question={q.text}
              busy={answer.isPending}
              onAnswer={send}
            />
          )}
        </form>
      )}
    </div>
  );
}

export function FileGlyph({ mime }: { mime: string }) {
  const look = { size: 18, strokeWidth: 1.5, className: "shrink-0 text-mute", "aria-hidden": true } as const;
  if (mime.startsWith("image/")) return <FileImage {...look} />;
  if (/sheet|csv|excel/.test(mime)) return <FileSpreadsheet {...look} />;
  if (/pdf|word|text|document/.test(mime)) return <FileText {...look} />;
  return <FileIcon {...look} />;
}
function Files({ files, parts, authored }: { files: FilePart[]; parts: Part[]; authored?: Message }) {
  const available = useHasAll(["messages.exclude_image"]);
  const may = useMay("messages.exclude_image");
  const exclude = useAction("messages.exclude_image");
  const review = async (message: Message, file: FilePart, part: number, label: string) => {
    if (
      await confirm({
        title: t("Exclude {name} from future AI replies?", { name: label }),
        about: t(
          "This image will stay visible in this chat and in Files. Chausar will leave it out of future requests in this chat. This cannot undo what the AI already received.",
        ),
        action: t("Exclude image"),
      })
    ) {
      exclude.mutate({
        conversation_id: message.conversation_id,
        message_id: message.id,
        expected_updated_at: message.updated_at,
        part,
        file_id: file.file_id,
      });
    }
  };
  const pictures = useStore(previews, (p) => p.pictures);
  const { save } = useFiles();
  const [showing, show] = useState<FilePart | null>(null);
  const preview = useMay("files.preview");
  const open = (f: FilePart) =>
    f.version != null && preview
      ? show(f)
      : f.version == null && canOpen("file")
        ? openPanel("file", f.file_id)
        : void save(f.file_id, f.name, f.version).catch((e) => toastError(asError(e)));
  return (
    <div className="my-2 flex flex-wrap gap-2">
      {files.map((f) => {
        const image = f.mime.startsWith("image/");
        const part = parts.indexOf(f);
        const label = files.some((other) => other !== f && other.name === f.name)
          ? t("{name}, attachment {number}", { name: f.name, number: files.indexOf(f) + 1 })
          : f.name;
        return (
          <div key={part} className="flex min-w-0 max-w-full flex-col items-start gap-1">
            {pictures && image ? (
              <button
                type="button"
                className="max-w-full"
                aria-label={t("Open {name}", { name: f.name })}
                onClick={() => open(f)}
              >
                <Picture
                  id={f.file_id}
                  version={f.version}
                  alt={f.name}
                  className="max-h-64! max-w-[min(20rem,100%)]!"
                />
              </button>
            ) : (
              <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1">
                <FileChip
                  name={f.name}
                  mime={f.mime}
                  size={f.size}
                  version={f.version}
                  onOpen={() => open(f)}
                />
                <Explore file={f} />
              </div>
            )}
            {image &&
              (f.excluded_at != null ? (
                <span role="status" className="text-xs text-fg2">
                  {t("Excluded from future AI replies")}
                  <span className="sr-only"> · {label}</span>
                </span>
              ) : authored && available && may ? (
                <Button
                  size="sm"
                  kind="ghost"
                  className="h-auto! min-h-7 max-w-full whitespace-normal!"
                  aria-label={t("Exclude from future AI replies · {name}", { name: label })}
                  disabled={exclude.isPending}
                  onClick={() => void review(authored, f, part, label)}
                >
                  {t("Exclude from future AI replies")}
                </Button>
              ) : null)}
          </div>
        );
      })}
      {showing && <AttachmentPreview file={showing} close={() => show(null)} />}
    </div>
  );
}
export function FileChip({
  name,
  mime,
  size,
  version,
  onOpen,
}: {
  name: string;
  mime: string;
  size: number;
  version?: number | null;
  onOpen: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onOpen}
      className="flex max-w-72 items-center gap-2.5 rounded-md border border-line-strong bg-surface px-3 py-2 text-left hover:bg-hover"
    >
      <FileGlyph mime={mime} />
      <span className="min-w-0">
        <span className="block truncate font-medium">{name}</span>
        <span className="nums block text-xs text-mute">
          {bytes(size)}
          {version != null && " · " + t("Version {n}", { n: version })}
        </span>
      </span>
    </button>
  );
}
