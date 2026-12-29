import { useState } from "react";
import type { Approval, Generation, Message, Part } from "@/contracts";
import { useHasAll, useOp } from "@/engine";
import { generationWords } from "@/features/content/words";
import { t } from "@/i18n";
import { Button, StateLabel } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { AssetCard } from "./attached";

type Reference = { id: string; kind: "video" | "image" };
const record = (v: unknown): v is Record<string, unknown> =>
  !!v && typeof v === "object" && !Array.isArray(v);

// The transcript supplies only a reference. Never take a URL, an asset list,
// a price or a decision to spend from a tool's reported output.
function reference(value: unknown): Reference | undefined {
  if (!record(value)) return;
  const { id, kind } = value;
  if (typeof id === "string" && /^gen_[\w-]{1,96}$/.test(id) && (kind === "image" || kind === "video"))
    return { id, kind };
}

function placed(output: unknown) {
  return record(output) && output.needs_confirmation === false ? reference(output.generation) : undefined;
}

export function approvedMedia(a: Approval, message: Message) {
  if (
    a.state === "done" &&
    a.tool === "content.generate" &&
    a.workspace_id === message.workspace_id &&
    a.actor.kind === "agent" &&
    a.actor.run_id === message.run_id &&
    message.sender.kind === "agent" &&
    a.actor.agent_id === message.sender.agent_id
  )
    return placed(a.result);
}

export function mediaReferences(parts: Part[]) {
  const assets = new Set<string>();
  const approvals = new Set<string>();
  const orders = new Map<string, Reference>();
  const paid = new Set<string>();
  for (const part of parts) {
    if (part.type === "card" && part.id) {
      if (part.kind === "asset") assets.add(part.id);
      if (part.kind === "approval") approvals.add(part.id);
    }
    if (part.type === "paid_media") paid.add(part.media.generation_id);
    if (part.type !== "tool" || part.state !== "done") continue;
    let ref;
    if (part.name === "content.generate") ref = placed(part.output);
    if (
      part.name === "content.generation_get" &&
      record(part.input) &&
      record(part.output) &&
      part.input.id === part.output.id
    )
      ref = reference(part.output);
    if (ref) orders.set(ref.id, ref);
  }
  for (const id of paid) orders.delete(id);
  return { assets, approvals, orders };
}

type Refs = ReturnType<typeof mediaReferences>;

export function GeneratedMedia({ message }: { message: Message }) {
  const refs = mediaReferences(message.parts);
  return (
    <>
      {[...refs.orders.values()].map((order) => (
        <Order key={order.id} order={order} shown={refs.assets} />
      ))}
      {[...refs.approvals].map((id) => (
        <Approved key={id} id={id} message={message} refs={refs} />
      ))}
    </>
  );
}

function Approved({ id, message, refs }: { id: string; message: Message; refs: Refs }) {
  const owner = useOwner();
  const approval = useOp("approvals.get", { id }, { enabled: !!owner });
  if (!owner || approval.error || approval.data?.id !== id) return null;
  const order = approvedMedia(approval.data, message);
  if (!order || refs.orders.has(order.id)) return null;
  return <Order key={order.id} order={order} shown={refs.assets} compact />;
}

export function useOpenOrders() {
  const can = useCan();
  const needs = ["content.assets", "content.projects", "content.generations"] as const;
  const supported = useHasAll(needs);
  return supported && needs.every(can) ? () => go("/content?view=generations") : undefined;
}

function Order({ order, shown, compact }: { order: Reference; shown: Set<string>; compact?: boolean }) {
  const can = useCan();
  const supported = useHasAll(["content.generation_get", "content.asset_get"]);
  const allowed = supported && can("content.generation_get") && can("content.asset_get");
  const q = useOp(
    "content.generation_get",
    { id: order.id },
    {
      enabled: allowed,
      topics: ["content", "content_generations"],
    },
  );
  const open = useOpenOrders();
  if (!allowed || q.isPending) return null;
  const g = q.data;
  const valid = !q.error && g?.id === order.id && g.kind === order.kind;
  if (valid && g.state === "done" && g.asset_ids.length)
    return <SavedOutputs generation={g} shown={shown} compact={compact} />;
  return (
    <div className="my-2 flex flex-wrap items-center gap-2 text-sm text-fg2">
      {valid && g.state !== "done" ? (
        <StateLabel state={g.state} words={generationWords} />
      ) : (
        <span role="status">{t("The saved result is unavailable.")}</span>
      )}
      {open && (
        <Button size="sm" kind="ghost" onClick={open}>
          {t("Open in Content")}
        </Button>
      )}
    </div>
  );
}

export function SavedOutputs({
  generation,
  shown,
  compact,
}: {
  generation: Generation;
  shown: Set<string>;
  compact?: boolean;
}) {
  const [expanded, expand] = useState(false);
  const ids = [...new Set(generation.asset_ids)].filter((id) => !shown.has(id));
  if (!ids.length) return null;
  return (
    <>
      {compact && (
        <Button size="sm" aria-expanded={expanded} onClick={() => expand(!expanded)}>
          {expanded ? t("Hide saved result") : t("Show saved result")}
        </Button>
      )}
      {(!compact || expanded) && ids.map((id) => <AssetCard key={id} id={id} />)}
    </>
  );
}
