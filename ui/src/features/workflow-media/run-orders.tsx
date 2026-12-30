import { useState } from "react";
import type {
  GenerateInput,
  GenerateOutcome,
  Generation,
  GenKind,
  WorkflowRunView,
  WorkflowStepView,
} from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { useOwner } from "@/shell/role";
import { GenerationDetails } from "../content/generation-details";
import { kindLabel } from "./fields";
import { decision, orderOf } from "./orders";
import { completedCall, ResultCredits } from "./result";
import { mediaKind } from "./request";

type Reference = { id: string; kind: GenKind };

// A step finishes when the order is saved. Its output is only a reference,
// never evidence of delivery, a current charge or an available file.
export function orderReference(step: WorkflowStepView): Reference | undefined {
  const call = completedCall(step);
  const result = step.output as GenerateOutcome | undefined;
  if (call?.tool !== "content.generate" || result?.needs_confirmation !== false) return;
  return reference(result.generation);
}

// A status lookup may show the current job but never adds a new order to the run.
export function lookupReference(step: WorkflowStepView) {
  const call = completedCall(step);
  if (call?.tool !== "content.generation_get") return;
  const g = step.output as Generation | undefined;
  if (call.lookupId === g?.id) return reference(g);
}

function reference(g?: Generation | null) {
  const kind = mediaKind(g?.kind);
  if (kind && typeof g?.id === "string" && /^gen_[\w-]{1,96}$/.test(g.id)) return { id: g.id, kind };
}

export function OrderResult({ order, input }: { order: Reference; input?: GenerateInput }) {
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
        <GenerationDetails
          key={g.id}
          g={g}
          credits={
            g.quote.paid &&
            input &&
            input.prompt === g.prompt &&
            input.kind === g.kind &&
            g.provider === g.quote.provider &&
            g.model === g.quote.model && <ResultCredits input={input} quote={g.quote} />
          }
        />
      ) : (
        <p>{t("The saved result is unavailable.")}</p>
      )}
    </section>
  );
}

export function runOrders(run: WorkflowRunView) {
  const orders = new Map<string, { order: Reference; names: string[]; input?: GenerateInput }>();
  if (run.mode !== "live") return [];
  for (const step of run.steps) {
    if (step.run_id !== run.id) continue;
    const order = orderReference(step);
    if (!order) continue;
    const item = orders.get(order.id) ?? { order, names: [], input: completedCall(step)?.input };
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
            {orders.map(({ order, names, input }) => (
              <li className="py-3 wrap-anywhere" key={order.id}>
                <p className="font-medium">{names.join(" · ")}</p>
                <OrderResult order={order} input={input} />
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
