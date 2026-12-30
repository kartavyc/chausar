import { useState } from "react";
import type { GenerateOutcome, GenKind, WorkflowRunView, WorkflowStepView } from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { useOwner } from "@/shell/role";
import { GenerationDetails } from "../content/generation-details";
import { kindLabel } from "./fields";
import { decision, orderOf } from "./orders";
import { mediaKind } from "./request";

type Reference = { id: string; kind: GenKind };

// A step finishes when the order is saved. Its output is only a reference,
// never evidence of delivery, a current charge or an available file.
export function orderReference(step: WorkflowStepView): Reference | undefined {
  if (
    step.state !== "done" ||
    step.pinned ||
    step.preview ||
    step.shortened ||
    !["media", "tool", "browser", "computer"].includes(step.kind)
  )
    return;
  const call = step.input as { tool?: unknown } | undefined;
  const result = step.output as GenerateOutcome | undefined;
  if (call?.tool !== "content.generate" || result?.needs_confirmation !== false) return;
  const g = result.generation;
  const kind = mediaKind(g?.kind);
  if (kind && typeof g?.id === "string" && /^gen_[\w-]{1,96}$/.test(g.id)) return { id: g.id, kind };
}

export function OrderResult({ order }: { order: Reference }) {
  const owner = useOwner();
  const available = useHas("content.generation_get");
  const read = !!owner && available;
  const q = useOp(
    "content.generation_get",
    { id: order.id },
    {
      enabled: read,
      topics: ["content", "content_generations"],
    },
  );
  if (!owner) return null;
  const g = q.data;
  return (
    <section className="text-sm wrap-anywhere">
      <h3 className="font-medium">
        {t("Media order")} · {kindLabel(order.kind)}
      </h3>
      {read && q.error ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : read && q.isPending ? (
        <p role="status">{t("Loading…")}</p>
      ) : read && g?.id === order.id && g.kind === order.kind ? (
        <>
          <GenerationDetails key={g.id} g={g} />
          {g.quote.paid && !g.charge && (
            <p className="text-fg2">
              {t("No charge recorded. Check the provider’s bill before ordering again.")}
            </p>
          )}
        </>
      ) : (
        <p>{t("The saved result is unavailable.")}</p>
      )}
    </section>
  );
}

export function runOrders(run: WorkflowRunView) {
  const orders = new Map<string, { order: Reference; names: string[] }>();
  if (run.mode !== "live") return [];
  for (const step of run.steps) {
    if (step.run_id !== run.id) continue;
    const order = orderReference(step);
    if (!order) continue;
    const item = orders.get(order.id) ?? { order, names: [] };
    const name = run.definition.nodes?.find((n) => n.id === step.node_id)?.title?.trim();
    item.names.push(name || step.node_id);
    orders.set(order.id, item);
  }
  return [...orders.values()];
}

export function RunOrders({ run }: { run: WorkflowRunView }) {
  const [open, setOpen] = useState(false);
  const owner = useOwner();
  const ws = useWorkspace();
  if (!owner || ws.id !== run.workspace_id) return null;
  const orders = runOrders(run);
  if (!orders.length) return null;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Media orders")}
      </Button>
      {open && (
        <Dialog
          open
          onOpenChange={setOpen}
          title={t("Media orders")}
          about={t(
            "Orders from the steps shown here can continue after the run ends. A new order may cost money again.",
          )}
        >
          <ul className="divide-y divide-line">
            {orders.map(({ order, names }) => (
              <li className="py-3 wrap-anywhere" key={order.id}>
                <p className="font-medium">{names.join(" · ")}</p>
                <OrderResult order={order} />
              </li>
            ))}
          </ul>
        </Dialog>
      )}
    </>
  );
}

export function MediaRetryNotice({ run, separate }: { run: WorkflowRunView; separate?: boolean }) {
  if (
    run.mode !== "live" ||
    !run.definition.nodes?.some((step) => {
      const tool = orderOf(step, run.definition.settings?.values);
      if (step.paused || tool?.name !== "content.generate" || decision(tool.input) === "quote") return false;
      const i = tool.input as { kind?: unknown; provider?: unknown } | undefined;
      return !(i?.kind === "voice" && (i.provider == null || i.provider === "system_speech"));
    })
  )
    return null;
  return (
    <p className="w-full text-sm text-fg2">
      {separate
        ? t(
            "Carried results stay as they are. An unfinished media step can place a new order in this attempt, even if the earlier order is still running. Check the provider’s bill first.",
          )
        : t(
            "Continuing skips completed steps. Earlier media orders may still finish and cost money. Check them before starting a new run.",
          )}
    </p>
  );
}
