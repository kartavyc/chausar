import type { McpServer } from "@/contracts";
import { mcpReconnectFailure } from "./mcp-reconnect";
import { historyLabel } from "./history-label";
/** One message's content, part by part. Everything unusual is a component of ours, never markup. */
import { ArrowUpRight, File as FileIcon, FileImage, FileSpreadsheet, FileText } from "lucide-react";
import { Fragment, type ReactNode, useState } from "react";
import {
  type CardKind,
  type FilePart,
  type Message,
  type Part,
  asError,
  useAction,
  useFiles,
  useHasAll,
} from "@/engine";
import { t } from "@/i18n";
import { MarkdownWebLinks } from "@/kit/markdown";
import { Suggestion } from "@/features/market/suggestion";
import { EarlierRequest, requestHistory } from "./earlier-request";
import { ChatConnectionRequest } from "./connection-request";
import { RequiredConnection, requested } from "@/features/connections/required";
import { said } from "@/i18n/said";
import { Button, StateIcon, advice, Markdown, bytes, confirm, cx, toastError, useStore } from "@/kit";
import { previews } from "@/kit/privacy";
import { Picture } from "@/kit/view";
import { ChatApp, Explore, AttachmentPreview } from "./apps";
import { canOpen, openPanel } from "@/shell/panel";
import { ProviderRecovery } from "./provider-recovery";
import { providerIssue } from "./provider-status";
import { ChartOrigin, VisualReply } from "./visual-reply";
import { ApprovalById } from "@/features/approvals/by-id";
import { Attached, drawn } from "./attached";
import { cardWords } from "./card-words";
import { RoutineCard } from "./routine-card";
import { SideResult, isSideResult } from "./side-result";
import { Plan, repeatsPlan } from "./message-plan";
import { storedPosition } from "./live";
import { groupProviderParts } from "./provider-help-source";
import { type Step, Steps, ToolActivity } from "./steps";
import { activityTools, displayParts, isActivityTool } from "./tool-progress";
import { ChatTasks } from "../t3-code/card";
import { ToolTable } from "./tool-table";
import { SaveMedia } from "./save-media";
import { GeneratedMedia } from "./generated-media";
import { PaidOrder } from "./paid-media";
import { useMay } from "@/shell/role";
import { SavedAccountRequest } from "./saved-account-request";
import { LocalFileRequest } from "./local-file-request";
import { renderChatWebLink } from "./web-link";
import { RoomDigest } from "./room-digest";
import { FirstTaskQuestion } from "./first-task-question";
import { Question } from "./message-question";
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
  for (const p of parts) {
    if (p.type === "question" && p.id.startsWith("qst_")) {
      if (shown.has(p.id)) continue;
      shown.add(p.id);
    }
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
  systemChat,
  requestingChat,
  firstTaskAgent,
  reactionScope,
  showSteps = false,
  activityMessage,
  liveRun = true,
  earlierReply,
  finding,
  reconnect,
}: {
  parts: Part[];
  visual?: boolean;
  messageId?: string;
  authored?: Message;
  systemChat?: string;
  requestingChat?: string;
  firstTaskAgent?: string;
  reactionScope?: string;
  showSteps?: boolean;
  activityMessage?: Message;
  liveRun?: boolean;
  earlierReply?: boolean;
  finding?: boolean;
  reconnect?: McpServer[];
}) {
  const live = activityMessage?.state === "writing" && liveRun;
  // Preserve durable part positions for helper panels, attachments and pinned charts.
  const displayed = displayParts(parts, live);
  const blocks = blocksOf(groupProviderParts(parts, displayed));
  const activity = activityMessage ? activityTools(parts, live) : [];
  const firstActivity = activity.length
    ? blocks.findIndex((block) => block.kind === "steps" && block.steps.some(isActivityTool))
    : -1;
  const renderBlock = (b: Block, i: number, history?: ReactNode) => {
    const part = b.kind === "one" ? b.part : null;
    if (part?.type === "paid_media") {
      const shown = new Set(parts.flatMap((p) => (p.type === "card" && p.kind === "asset" ? [p.id] : [])));
      return <PaidOrder key={part.media.generation_id} media={part.media} shown={shown} />;
    }
    if (part?.type === "error") {
      const target = mcpReconnectFailure(part);
      if (
        target &&
        reconnect?.some((server) => server.id === target.id && server.reconnect_epoch === target.epoch)
      )
        return null;
    }
    if (part?.type === "plan") {
      // The engine may also ask for this exact snapshot. Leave the decision open and fold only the duplicate.
      const same = repeatsPlan(part.steps, parts);
      return <Plan key={i} steps={part.steps} live={activityMessage ? live : undefined} repeated={same} />;
    }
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
                {t("Automated update")} · <bdi className="wrap-anywhere">{part.sender_name}</bdi>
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
          <ToolActivity
            message={activityMessage}
            tools={activity}
            live={live}
            earlierReply={earlierReply}
            expanded={showSteps}
          />
        )}
        <Steps
          steps={b.steps}
          expanded={showSteps}
          separateTools={firstActivity >= 0}
          source={
            messageId && requestingChat
              ? (step) => ({
                  chat: requestingChat,
                  message: messageId,
                  index: storedPosition(parts, displayed.indexOf(step)),
                })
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
      <Files
        key={i}
        files={b.files}
        parts={parts}
        authored={authored}
        reply={visual ? activityMessage : undefined}
      />
    ) : isSideResult(b.part) ? (
      messageId ? (
        <SideResult key={i} id={messageId} />
      ) : null
    ) : b.part.type === "card" && b.part.kind === "approval" ? (
      activityMessage?.sender.kind === "agent" &&
      activityMessage.run_id &&
      typeof b.part.id === "string" &&
      b.part.id ? (
        <div className="my-3" key={b.part.id}>
          <ApprovalById id={b.part.id} said message={activityMessage} />
        </div>
      ) : null
    ) : b.part.type === "card" && b.part.kind === "connection" && activityMessage ? (
      typeof b.part.id === "string" && requested(b.part.id) ? (
        <ChatConnectionRequest
          key={i}
          message={activityMessage}
          target={b.part.id}
          expanded={finding || showSteps}
        >
          {history}
        </ChatConnectionRequest>
      ) : null
    ) : b.part.type === "card" && b.part.kind === "package" ? (
      visual && messageId && typeof b.part.id === "string" ? (
        <Suggestion key={i} reference={b.part.id} message={messageId} />
      ) : null
    ) : b.part.type === "question" && b.part.id.startsWith("sar_") ? (
      requestingChat && messageId ? (
        <SavedAccountRequest key={b.part.id} part={b.part} chat={requestingChat} message={messageId} />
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
      <Question key={b.part.id} part={b.part} reactionScope={reactionScope} message={activityMessage} />
    ) : (
      <One
        key={i}
        part={b.part}
        systemChat={systemChat}
        visual={visual}
        source={
          visual && messageId && (b.part.type === "view" || b.part.type === "text")
            ? { message_id: messageId, part: parts.indexOf(b.part) }
            : undefined
        }
      />
    );
  };
  function renderBlocks() {
    const history = requestHistory(activityMessage, parts);
    const first = blocks[0];
    if (!history || !first || blocks.length < 2) return blocks.map((b, i) => renderBlock(b, i));

    const rest = blocks.slice(1).map((b, index) => renderBlock(b, index + 1));
    // Only the account card knows whether its exact sign-in is still pending.
    if (history === "connection") return renderBlock(first, 0, rest);
    return (
      <>
        {renderBlock(first, 0)}
        <EarlierRequest expanded={finding}>{rest}</EarlierRequest>
      </>
    );
  }
  return (
    <MarkdownWebLinks value={renderChatWebLink}>
      {renderBlocks()}
      {visual && activityMessage && <GeneratedMedia key={activityMessage.id} message={activityMessage} />}
      {visual && activityMessage && <ChatTasks message={activityMessage} />}
    </MarkdownWebLinks>
  );
}

function One({
  part: p,
  systemChat,
  visual,
  source,
}: {
  part: Part;
  systemChat?: string;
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
    case "error":
      return <Trouble error={p.error} chat={systemChat} />;
    default:
      return null;
  }
}

function Card({ kind, id }: { kind: CardKind; id: string }) {
  if (kind === "connection") return <RequiredConnection target={id} />;
  if (kind === "routine") return <RoutineCard id={id} />;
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

/** Offer only the recovery the engine identified. An uncertain outside action is never a retry. */
function Trouble({ error, chat }: { chat?: string; error: Extract<Part, { type: "error" }>["error"] }) {
  const data = (error.data ?? {}) as Record<string, unknown>;
  const mayOpen = useMay("runs.get");
  const mayCheck = useMay("receipts.get");
  const uncertain = error.code === "uncertain";
  const receipt = typeof data.receipt_id === "string" ? data.receipt_id : undefined;
  const run = typeof data.review_run === "string" ? data.review_run : undefined;
  const issue = providerIssue(error);
  const action =
    uncertain && receipt && mayCheck && canOpen("receipt") ? (
      <Button size="sm" onClick={() => openPanel("receipt", receipt)}>
        {t("Check the receipt")}
      </Button>
    ) : run && mayOpen ? (
      <Button size="sm" onClick={() => openPanel("run", run)}>
        {t("Open run")}
      </Button>
    ) : uncertain ? null : typeof data.connector === "string" && data.connector ? (
      <RequiredConnection
        target={
          typeof data.connection_id === "string" && data.connection_id
            ? [data.connector, data.connection_id].join(":")
            : data.connector
        }
      />
    ) : issue ? (
      <ProviderRecovery
        issue={issue}
        id={typeof data.provider === "string" ? data.provider : undefined}
        reply={
          chat &&
          issue === "credit" &&
          typeof data.reply_run === "string" &&
          typeof data.reply_turn === "number"
            ? { chat, id: data.reply_run, turn: data.reply_turn }
            : undefined
        }
      />
    ) : null;
  const recovery = uncertain
    ? t("Check whether this happened before trying anything else.")
    : said(advice(error.recovery));
  const explanation = said(error.message);
  const more = recovery && recovery !== explanation;
  return (
    <div
      role="alert"
      className="my-3 flex flex-wrap items-start gap-x-2.5 gap-y-2 border-l-2 border-line-strong py-1 pl-3 text-sm"
    >
      <StateIcon tone={uncertain ? "needs" : "trouble"} className="mt-0.5" />
      <div className="min-w-0 flex-1 basis-56 wrap-anywhere">
        <p className="font-medium">{recovery || explanation}</p>
        {more &&
          (explanation.length > 180 && !uncertain ? (
            <details className="mt-1 text-sm text-fg2">
              <summary className="w-fit cursor-pointer">{t("Error details")}</summary>
              <p dir="auto">{explanation}</p>
            </details>
          ) : (
            <p className="text-sm text-fg2" dir="auto">
              {explanation}
            </p>
          ))}
      </div>
      {action}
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
function Files({
  files,
  parts,
  authored,
  reply,
}: {
  files: FilePart[];
  parts: Part[];
  authored?: Message;
  reply?: Message;
}) {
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
    <div className="mt-2.5 mb-1 flex flex-wrap gap-2">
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
            {reply && <SaveMedia message={reply} file={f} part={part} />}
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
      {showing &&
        files.some(
          (f) =>
            f.file_id === showing.file_id &&
            f.version === showing.version &&
            f.sha256 === showing.sha256 &&
            f.name === showing.name,
        ) && <AttachmentPreview file={showing} close={() => show(null)} />}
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
      className="flex max-w-[min(18rem,100%)] items-center gap-2.5 rounded-lg border border-line bg-surface px-3 py-2 text-left shadow-[0_1px_2px_rgb(0_0_0/0.04)] hover:border-line-strong hover:bg-hover motion-safe:transition-colors"
    >
      <FileGlyph mime={mime} />
      <span className="min-w-0">
        <span className="block truncate text-sm font-medium" title={name}>
          {name}
        </span>
        <span className="nums block text-xs text-mute">
          {bytes(size)}
          {version != null && " · " + t("Version {n}", { n: version })}
        </span>
      </span>
    </button>
  );
}
