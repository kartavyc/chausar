/** A directory of what the chat actually contains. Never run a button, load a
 * referenced URL or pass a sibling form through to a result preview. */
import type { FilePart, Message, Sender, ToolPart } from "@/engine";
import { readView, type View as ViewSpec } from "@/kit/view/spec";
import { type ChartData, isChartLanguage, readChart } from "./chart-data";
import { readOutput } from "./outside";
import { parseReplyTable, toDataViewTable } from "./reply-blocks";

type Visual = Extract<ViewSpec, { type: "chart" | "table" }>;
type Action = "save" | "move" | "copy" | "restore";
type Item =
  | { kind: "file"; file: FilePart; path?: string; from?: string; action?: Action; attached?: boolean }
  | {
      kind: "change";
      path: string;
      status?: "removed" | "draft" | "withheld" | "folder" | Action;
      ended?: "failed" | "stopped";
    }
  | { kind: "chart" | "table"; name: string; columns: string[]; count: number; view: Visual | ChartData };
export type Result = Item & { key: string; message: string; sender: Sender; at: number };

function collect(view: ViewSpec | null, out: Item[], heading = "") {
  if (!view) return;
  if (view.type === "stack" || view.type === "row") {
    let current = heading;
    for (const child of view.items) {
      if (child.type === "text" && child.size === "heading") current = child.text;
      else collect(child, out, current);
    }
  } else if (view.type === "chart" || view.type === "table") {
    const chart = view.type === "chart";
    const columns = chart ? [view.x, ...view.series.map((s) => s.label)] : view.columns.map((c) => c.label);
    const count = chart ? view.data.length : view.rows.length;
    out.push({
      kind: view.type,
      name: heading || columns.slice(chart ? 1 : 0).join(", "),
      columns,
      count,
      view,
    });
  }
}

/** Only complete top-level fences. A chart example inside a longer code
 * sample (or a malformed chart) is still just text. */
function charts(text: string, out: Item[]) {
  if (!text.includes("```") && !text.includes("~~~")) return;
  let fence: { mark: string; language: string; from: number } | null = null;
  const lines = text.split(/\r?\n/);
  for (const [index, line] of lines.entries()) {
    const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    if (!match) continue;
    const mark = match[1]!;
    const info = match[2]!.trim();
    if (!fence) {
      fence = { mark, language: info.split(/\s+/, 1)[0]!.toLowerCase(), from: index + 1 };
      continue;
    }
    if (info || mark[0] !== fence.mark[0] || mark.length < fence.mark.length) continue;
    if (isChartLanguage(fence.language)) {
      const view = readChart(fence.language, lines.slice(fence.from, index).join("\n"));
      if (view)
        out.push({
          kind: "chart",
          name: view.title || view.header.slice(1).join(", "),
          columns: view.header,
          count: view.rows.length,
          view,
        });
    } else if (fence.language === "table") {
      const table = parseReplyTable(lines.slice(fence.from, index).join("\n"));
      if (table)
        out.push({
          kind: "table",
          name: table.title,
          columns: table.columns.map((c) => c.label),
          count: table.rows.length,
          view: toDataViewTable(table),
        });
    }
    fence = null;
  }
}

const relative = (path: unknown): path is string =>
  typeof path === "string" &&
  !!path &&
  path.trim() === path &&
  path.length <= 2048 &&
  !/^(?:[a-z][\w+.-]*:|[/\\~])|[\p{Cc}\p{Cf}\\]|(?:^|\/)\.{1,2}(?:$|\/)/iu.test(path);
const object = (v: unknown): Record<string, unknown> | undefined =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined;

/** The file store returns the version written. A provider's list of changed
 * paths has no such binding, so a path alone only links back to its message. */
function changes(part: ToolPart, ws: string, out: Item[]) {
  if (part.state !== "done") return;
  if (part.name === "files.changed" && Array.isArray(part.output)) {
    for (const path of new Set(part.output.filter(relative))) out.push({ kind: "change", path });
  }
  const input = object(part.input);
  // mkdir can also succeed for an existing folder. It confirms the target,
  // but doesn't tell us whether the agent created it.
  if (part.name === "files.mkdir" && relative(input?.path)) {
    const pieces = readOutput(part.output).pieces;
    const entry = pieces.length === 1 && object(pieces[0]?.value);
    if (
      entry &&
      entry.kind === "folder" &&
      entry.path === input.path &&
      (entry.workspace_id == null || entry.workspace_id === ws)
    )
      out.push({ kind: "change", path: input.path, status: "folder" });
    return;
  }
  if (part.name === "files.remove" && relative(input?.path)) {
    const pieces = readOutput(part.output).pieces;
    const receipt = pieces.length === 1 ? object(pieces[0]?.value) : undefined;
    const count = receipt?.trashed;
    if (
      (receipt?.workspace_id == null || receipt.workspace_id === ws) &&
      typeof count === "number" &&
      Number.isSafeInteger(count) &&
      count > 0
    )
      out.push({ kind: "change", path: input.path, status: "removed" });
    return;
  }
  const action =
    part.name === "files.write"
      ? "save"
      : part.name === "files.move"
        ? "move"
        : part.name === "files.copy"
          ? "copy"
          : part.name === "files.restore"
            ? "restore"
            : undefined;
  if (!action) return;
  const pieces = readOutput(part.output).pieces;
  const data = pieces.length === 1 ? pieces[0]?.value : undefined;
  const from = (action === "move" || action === "copy") && relative(input?.from) ? input.from : undefined;
  const start = out.length;
  for (const value of Array.isArray(data) ? data : [data]) {
    const f = object(value);
    if (
      f &&
      f.workspace_id === ws &&
      typeof f.id === "string" &&
      /^file_[\w-]+$/.test(f.id) &&
      typeof f.version === "number" &&
      Number.isSafeInteger(f.version) &&
      f.version > 0 &&
      typeof f.size === "number" &&
      Number.isSafeInteger(f.size) &&
      f.size >= 0 &&
      typeof f.mime === "string" &&
      typeof f.name === "string" &&
      relative(f.name) &&
      !f.name.includes("/") &&
      (f.path === undefined || relative(f.path))
    ) {
      // Keep the change visible without offering an unfinished or withheld
      // revision alongside finished attachments as a downloadable result.
      const blocked = f.withheld != null || (f.state != null && f.state !== "live");
      const incomplete = f.draft === true || (Array.isArray(f.missing) && f.missing.length > 0);
      if (blocked || incomplete) {
        out.push({
          kind: "change",
          path: relative(f.path) ? f.path : f.name,
          status: blocked ? "withheld" : "draft",
        });
        continue;
      }
      out.push({
        kind: "file",
        action,
        path: relative(f.path) ? f.path : undefined,
        from,
        file: {
          type: "file",
          file_id: f.id,
          name: f.name,
          mime: f.mime,
          version: f.version,
          size: f.size,
          sha256: typeof f.sha256 === "string" && /^[a-f0-9]{64}$/.test(f.sha256) ? f.sha256 : undefined,
        },
      });
    }
  }
  // The live step for a private write is only activity. Without a verified
  // receipt it says nothing about which revision, if any, was published.
  if (action === "save" && input?.attach_to_reply === true) return;
  if (start === out.length) {
    const path = action === "save" ? input?.path : input?.to;
    if (relative(path)) out.push({ kind: "change", path });
  }
}

export function results(m: Message): Result[] {
  // A workspace write has its own receipt. It becomes a chat result only when
  // the agent finishes the reply successfully.
  if (m.sender.kind === "agent" && m.state !== "complete") return [];
  const items: Item[] = [];
  for (const part of m.parts) {
    if (part.type === "file") items.push({ kind: "file", file: part, attached: true });
    if (m.sender.kind !== "agent") continue;
    if (part.type === "tool") changes(part, m.workspace_id, items);
    if (part.type === "view") collect(readView(part.spec), items);
    if (part.type === "text") charts(part.text, items);
  }
  // A host receipt can follow the attachment when the provider omitted the
  // step. Match within this message only, and consume each save at most once.
  const distinct = items.filter((attachment) => {
    if (m.sender.kind !== "agent" || attachment.kind !== "file" || attachment.action) return true;
    const part = attachment.file;
    if (!part.version || !part.sha256) return true;
    const write = items.findLast(
      (item) =>
        item.kind === "file" &&
        item.action === "save" &&
        !item.attached &&
        item.file.file_id === part.file_id &&
        item.file.version === part.version &&
        // Legacy receipts mask the hash. A mismatch when present vetoes a match.
        (!item.file.sha256 || item.file.sha256 === part.sha256) &&
        item.file.size === part.size &&
        item.file.mime === part.mime &&
        item.file.name === part.name,
    );
    if (write?.kind !== "file") return true;
    write.file = part;
    write.attached = true;
    return false;
  });
  return distinct.map((item, n) => ({
    ...item,
    key: m.id + "-" + m.updated_at + "-" + n,
    message: m.id,
    sender: m.sender,
    at: m.created_at,
  }));
}

// A completed tool can change the workspace even when the rest of the turn
// stops. Keep only a link to that step. A staged write, attachment, proposed
// path or unfinished operation is never proof that the file was saved.
export function directoryEntries(m: Message): Result[] {
  if (m.state === "complete") return results(m);
  if (m.sender.kind !== "agent" || (m.state !== "stopped" && m.state !== "failed")) return [];
  const out: Result[] = [];
  for (const part of m.parts) {
    if (part.type !== "tool" || (part.name === "files.write" && object(part.input)?.attach_to_reply === true))
      continue;
    const receipts: Item[] = [];
    changes(part, m.workspace_id, receipts);
    for (const receipt of receipts) {
      if (receipt.kind !== "file" && receipt.kind !== "change") continue;
      if (receipt.kind === "change" && !receipt.status && part.name !== "files.changed") continue;
      out.push({
        kind: "change",
        ended: m.state,
        status: receipt.kind === "file" ? receipt.action : receipt.status,
        path: receipt.kind === "file" ? (receipt.path ?? receipt.file.name) : receipt.path,
        key: m.id + "-" + m.updated_at + "-step-" + out.length,
        message: m.id,
        sender: m.sender,
        at: m.created_at,
      });
    }
  }
  return out;
}

// A repost is an attachment, not a new edit.
export function changeKind(item: Result) {
  if (item.sender.kind !== "agent") return;
  if (item.kind === "file") return item.action;
  if (item.kind === "change") return item.status ?? "reported";
}
export type ChangeFilter = NonNullable<ReturnType<typeof changeKind>> | "all";
export function matchesChange(item: Result, agent: string, action: ChangeFilter) {
  const kind = changeKind(item);
  return (
    !!kind &&
    item.sender.kind === "agent" &&
    (!agent || agent === item.sender.agent_id) &&
    (action === "all" || action === kind)
  );
}

export function chatItems(messages: Message[], ws: string, chat: string) {
  return messages.flatMap((m) =>
    m.workspace_id === ws && m.conversation_id === chat ? directoryEntries(m).reverse() : [],
  );
}
