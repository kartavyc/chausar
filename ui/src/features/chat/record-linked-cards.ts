import type { Message, ProductBlockSource, ProductCard, Task } from "@/contracts";
import type { useCall } from "@/engine";
import { taskWords } from "@/features/work/words";
import { t } from "@/i18n";
import { full } from "@/kit/format";
import { summarizeRecordCard } from "./record-cards";
import { recordReplyBlocks } from "./record-markdown";

export type RecordCardAccess = { tasks?: boolean; products?: boolean };
export type LinkedRecordCards = {
  tasks: ReadonlyMap<string, string>;
  products: ReadonlyMap<number, ReadonlyMap<number, string>>;
};

function recordTask(task: Task, m: Message, id: string) {
  // Visibility on the Work board alone does not make a task part of this conversation.
  if (
    task?.id !== id ||
    task.workspace_id !== m.workspace_id ||
    task.conversation_id !== m.conversation_id ||
    typeof task.title !== "string" ||
    !task.title.trim() ||
    !Object.hasOwn(taskWords, task.state)
  )
    return "";
  const status = taskWords[task.state]![1];
  const detail = task.problem ?? task.result;
  const due = task.due_at;
  return summarizeRecordCard((visible) =>
    [
      t("Attached card · {kind}", { kind: t("Task") }),
      `${visible(task.title)} · ${t(status)}`,
      typeof detail === "string" && detail
        ? visible(detail)
        : !detail && typeof due === "number" && Number.isFinite(new Date(due).getTime())
          ? `${t("Due")} · ${full(due, { timeZone: "UTC" })} UTC`
          : "",
    ]
      .filter(Boolean)
      .join("\n"),
  );
}

function recordProducts(products: ProductCard[], block: ProductBlockSource) {
  if (!Array.isArray(products) || !products.length || products.length > 12) return "";
  const lines = [t("Product comparison")];
  let omittedMedia = false;
  for (const [index, product] of products.entries()) {
    const source = product?.source?.block;
    if (
      source?.conversation_id !== block.conversation_id ||
      source.message_id !== block.message_id ||
      source.updated_at !== block.updated_at ||
      source.part !== block.part ||
      source.line !== block.line ||
      product.source.item !== index ||
      typeof product.title !== "string" ||
      !product.title.trim()
    )
      return "";
    lines.push(
      summarizeRecordCard((visible) =>
        [
          `- ${visible(product.title)}`,
          ...[product.price, product.store, product.variant, product.detail]
            .filter((value): value is string => typeof value === "string" && !!value.trim())
            .map((value) => `  ${visible(value)}`),
          product.in_stock === false && `  ${t("Out of stock")}`,
        ]
          .filter(Boolean)
          .join("\n"),
      ),
    );
    omittedMedia ||= !!(product.href || product.photo_hosts?.length);
  }
  if (omittedMedia) lines.push(t("Card content omitted"));
  return lines.join("\n");
}

export function readLinkedRecordCards(
  call: ReturnType<typeof useCall>,
  signal: AbortSignal,
  access: RecordCardAccess,
) {
  const tasks = new Map<string, string>();
  // Bound extra requests for a transcript with many unique attachments. Later cards keep their omission marker.
  let remaining = 200;
  async function read(summary: () => Promise<string>) {
    if (!remaining) return "";
    remaining--;
    signal.throwIfAborted();
    try {
      const text = await summary();
      signal.throwIfAborted();
      return text;
    } catch {
      signal.throwIfAborted();
      return "";
    }
  }

  return async (m: Message): Promise<LinkedRecordCards> => {
    const products = new Map<number, Map<number, string>>();
    for (const [index, part] of m.parts.entries()) {
      if (
        access.tasks &&
        part.type === "card" &&
        part.kind === "task" &&
        typeof part.id === "string" &&
        part.id &&
        !tasks.has(part.id)
      ) {
        const id = part.id;
        tasks.set(id, await read(async () => recordTask(await call("tasks.get", { id }, signal), m, id)));
      }
      if (
        !access.products ||
        !remaining ||
        m.state !== "complete" ||
        m.sender.kind !== "agent" ||
        part.type !== "text"
      )
        continue;
      for (const fence of recordReplyBlocks(part.text)) {
        if (typeof fence === "string" || fence.kind !== "products" || fence.source.length > 24_000) continue;
        const block = {
          conversation_id: m.conversation_id,
          message_id: m.id,
          updated_at: m.updated_at,
          part: index,
          line: fence.line,
        };
        const text = await read(async () =>
          recordProducts(await call("messages.products", { block, text: fence.source }, signal), block),
        );
        if (!text) continue;
        const lines = products.get(index) ?? new Map();
        lines.set(fence.line, text);
        products.set(index, lines);
      }
    }
    return { tasks, products };
  };
}
