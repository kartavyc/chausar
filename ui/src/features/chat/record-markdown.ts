import type { Agent, Message, Part } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { cardWords } from "./card-words";
import { recordView } from "./record-view";
import { recordCard, summarizeRecordCard } from "./record-cards";
import { isChartLanguage } from "./chart-data";
import { messageAuthor } from "./message-author";
import { historyLabel } from "./history-label";
import { excerpt, messageQuotes, type CheckedQuote } from "./message-quote-range";
import { paidWords } from "./paid-media";
import { teammate } from "./teammate";
import type { LinkedRecordCards } from "./record-linked-cards";

type Sender = Message["sender"];
export type RecordNames = (sender: Sender) => string;

export function recordNames(
  workspace: string,
  agents: readonly Pick<Agent, "id" | "workspace_id" | "name" | "lead">[],
  people: readonly { device_id: string; name: string }[],
): RecordNames {
  const byAgent = new Map(agents.filter((a) => a.workspace_id === workspace).map((a) => [a.id, a]));
  const byPerson = new Map(people.map((p) => [p.device_id, cleanText(p.name)]));
  return (sender) => {
    switch (sender.kind) {
      case "owner":
        return t("Workspace owner");
      case "person":
        if (sender.device_id.startsWith("author_")) return t("Earlier writer · name unavailable");
        return byPerson.get(sender.device_id) || t("Teammate");
      case "agent":
        return agentName(byAgent.get(sender.agent_id));
      case "chausar":
        return "Chausar";
    }
  };
}

const inline = (text: string) => cleanText(text).replace(/[\\`*_{}[\]()<>#!|~&]/g, "\\$&");

// Message text can contain active HTML, image links or custom application blocks.
// A fence longer than any in the text displays it without evaluating it.
function literal(text: string) {
  if (!text.trim()) return "";
  const normalized = text.replace(/\r\n?/g, "\n");
  const length = [...normalized.matchAll(/~{3,}/g)].reduce((max, run) => Math.max(max, run[0].length + 1), 3);
  const fence = "~".repeat(length);
  return `${fence}\n${normalized.trimEnd()}\n${fence}`;
}

const appFences = new Set([
  "teammate",
  "settings",
  "poster",
  "offer",
  "products",
  "form",
  "table",
  "chart",
  "mermaid",
  "mmd",
  "html",
]);
const liveCards = new Set([
  "approval",
  "asset",
  "connection",
  "dashboard",
  "object",
  "receipt",
  "routine",
  "task",
  "workflow",
]);

export type RecordFence = { kind: string; line: number; source: string };

/** Separate reply cards from prose without ever copying an unclosed card's source. */
export function recordReplyBlocks(text: string): (string | RecordFence)[] {
  let open: { mark: string; omit: boolean; kind: string; line: number; lines: string[] } | undefined;
  const lines = text.split(/\r\n?|\n/).flatMap((line, index): (string | RecordFence)[] => {
    const fence = /^\s*(?:(?:>|[-+*]|\d+[.)])\s*)*(`{3,}|~{3,})(.*)$/.exec(line);
    if (open) {
      if (fence?.[1]?.startsWith(open.mark) && !fence[2]?.trim()) {
        const shown = open.omit
          ? [{ kind: open.kind, line: open.line, source: open.lines.join("\n") }]
          : [line];
        open = undefined;
        return shown;
      }
      if (open.omit) {
        open.lines.push(line);
        return [];
      }
      return [line];
    }
    if (!fence) return [line];
    const mark = fence[1]!;
    const info = fence[2] ?? "";
    if (mark[0] === "`" && info.includes("`")) return [line];
    const kind = info.trim().toLowerCase().split(/\s/, 1)[0] ?? "";
    open = { mark, omit: appFences.has(kind) || isChartLanguage(kind), kind, line: index + 1, lines: [] };
    return open.omit ? [] : [line];
  });
  if (open?.omit) lines.push(t("Card content omitted"));
  return lines;
}

function replyText(message: Message, part: number, text: string, cards?: LinkedRecordCards) {
  return recordReplyBlocks(text)
    .map((block) => {
      if (typeof block === "string") return block;
      const { kind, line, source } = block;
      let summary;
      if (kind === "teammate") {
        const proposal = teammate(message, part, line, source);
        if (proposal) {
          summary = summarizeRecordCard((visible) =>
            [
              t("Suggested teammate"),
              visible(proposal.name),
              visible(proposal.title),
              t("First assignment"),
              visible(proposal.task),
            ].join("\n"),
          );
        }
      } else if (kind === "products") {
        summary = cards?.products.get(part)?.get(line);
      } else {
        summary = recordCard(kind, source);
      }
      return summary || t("Card content omitted");
    })
    .join("\n");
}

function attachment(name: string) {
  const path = /^\w+:\/\//.test(name) ? name.replace(/[?#].*$/s, "") : name;
  const base = cleanText(path.split(/[/\\]/).at(-1)) || t("File");
  const length = [...base.matchAll(/`+/g)].reduce((max, run) => Math.max(max, run[0].length + 1), 1);
  const ticks = "`".repeat(length);
  const span = base.startsWith("`") || base.endsWith("`") ? ` ${base} ` : base;
  return `- ${ticks}${span}${ticks}`;
}

function checklist(items: readonly string[], selected: readonly string[]) {
  return items
    .map(
      (item, i) =>
        `- [${selected.includes(item) ? "x" : " "}] ${String.fromCharCode(65 + i)}. ${inline(item)}`,
    )
    .join("\n");
}

function question(q: Extract<Part, { type: "question" }>, names: RecordNames) {
  // Private reviews have their own audience.
  if (q.id.startsWith("lfr_") || q.id.startsWith("sar_")) return "";
  const plan = q.id.startsWith("pln");
  const closed = q.gone;
  const answer = !closed && q.answered_by && q.answer ? q.answer : undefined;
  const options = q.options ?? [];
  const choices: string[] = [];
  let typed = answer ?? "";
  if (answer && options.includes(answer)) {
    choices.push(answer);
    typed = "";
  } else if (answer && q.multiple && !options.some((o) => o.includes(","))) {
    // The question card saves picked options first, followed by the optional typed reply.
    const tokens = answer.split(", ");
    for (const option of tokens) {
      if (!options.includes(option) || choices.includes(option)) break;
      choices.push(option);
    }
    typed = tokens.slice(choices.length).join(", ");
  }
  const status = closed
    ? t("Question closed")
    : q.answer
      ? q.answered_by
        ? t("Answered by {name}", { name: names(q.answered_by) })
        : t("Question answered")
      : t("Waiting for an answer");
  return [
    `**${inline(status)}**`,
    literal(plan ? t("Start with this plan?") + "\n" + q.text.split("\n").slice(1).join("\n") : q.text),
    checklist(plan ? options.map((o) => t(o)) : options, plan ? choices.map((o) => t(o)) : choices),
    closed ? literal(said(closed)) : literal(plan ? t(typed) : typed),
  ]
    .filter(Boolean)
    .join("\n\n");
}

export const recordTitle = (title: string) => `# ${inline(title) || inline(t("Conversation"))}\n\n`;
export const recordReply = (label: string) => `_${inline(t("Reply to {name}", { name: label }))}_\n\n`;

export function recordPassage(m: Message, quote: CheckedQuote) {
  const part = m.parts[quote.part];
  if (
    part?.type !== "text" ||
    (m.sender.kind === "agent" && replyText(m, quote.part, part.text) !== part.text)
  )
    return "";
  const text = excerpt(m, quote);
  return text ? literal(text) + "\n\n" : "";
}

export function recordSection(m: Message, names: RecordNames, source: string, cards?: LinkedRecordCards) {
  const words: string[] = [];
  const files: string[] = [];
  const update = m.parts.find((p) => p.type === "automated_update" || p.type === "room_digest");
  const author = (m.sender.kind === "chausar" && cleanText(update?.sender_name)) || messageAuthor(m, names);
  const passages = messageQuotes(m.parts).map((quote) => ({
    quote,
    text: "",
    comment: quote.comment.trim() ? literal(quote.comment) + "\n\n" : "",
  }));
  for (const [index, p] of m.parts.entries()) {
    switch (p.type) {
      case "imported_turn":
        words.push(literal(`${historyLabel(p.source, p.speaker)}\n${p.text}`));
        break;
      case "text":
        words.push(literal(m.sender.kind === "agent" ? replyText(m, index, p.text, cards) : p.text));
        break;
      case "team_post":
        words.push(literal(p.text));
        files.push(...(p.attachments ?? []).map((file) => attachment(file.name)));
        break;
      case "automated_update":
      case "web_excerpt":
        words.push(literal(p.text));
        break;
      case "room_digest":
        words.push(`_${inline(t("Room digest"))} · ${inline(tn(p.count, "1 update", "{n} updates"))}_`);
        break;
      case "note":
        words.push(literal(said(p.text)));
        break;
      case "file":
        files.push(attachment(p.name));
        break;
      case "card": {
        const task = p.kind === "task" ? cards?.tasks.get(p.id) : undefined;
        if (task) {
          words.push(literal(task));
        } else if (typeof p.id === "string" && p.id && Object.hasOwn(cardWords, p.kind)) {
          words.push(`_${inline(t("Attached card · {kind}", { kind: t(cardWords[p.kind]) }))}_`);
          if (liveCards.has(p.kind)) words.push(`_${inline(t("Card content omitted"))}_`);
        } else {
          words.push(`_${inline(t("Card content omitted"))}_`);
        }
        break;
      }
      case "view":
        words.push(literal(recordView(p.spec) || t("Card content omitted")));
        break;
      case "question":
        words.push(question(p, names));
        break;
      case "plan":
        words.push(p.steps.map((s) => `- [${s.state === "done" ? "x" : " "}] ${inline(s.text)}`).join("\n"));
        break;
      case "paid_media":
        words.push(literal(paidWords({ ...p.media, why: undefined })));
        break;
      case "error":
        words.push(literal(said(p.error.message)));
        break;
      case "context_reset":
        words.push(`_${inline(t("New chat started here"))}_`);
        break;
    }
  }
  const highlights = words.filter(Boolean);
  if (files.length) highlights.push(`**${inline(t("Attachments"))}**\n\n${files.join("\n")}`);
  if (!highlights.length && !passages.length) return;
  const time = new Date(m.created_at).toISOString().slice(0, 16).replace("T", " ") + " UTC";
  const label = `${cleanText(author)} · ${time}`;
  const markers = [
    label,
    source,
    m.parts.some((p) => p.type === "team_post") && t("Team post"),
    update?.type === "automated_update" &&
      (m.sender.kind === "agent" && update.sender_name === "Follow-up suggestion"
        ? t("Follow-up suggestion")
        : t("Automated update")),
    m.pinned && t("Pinned"),
    m.state === "stopped" && t("Stopped here"),
  ];
  const heading = `## ${inline(markers.filter(Boolean).join(" · "))}\n\n`;
  const body = highlights.join("\n\n") + "\n\n";
  return { label, heading, body, passages, replyTo: m.reply_to, seq: m.seq };
}
