import { type ReactNode, useState } from "react";
import type { Generation } from "@/contracts";
import { useAction, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Load, StateLabel, clock, date } from "@/kit";
import { useCan } from "@/shell/role";
import { Player, Download } from "./assets";
import { TOPICS } from "./common";
import { GenerationPrice, inactiveOrder, PriceActions } from "./spend";
import { generationWords } from "./words";

function orderNotice(g: Generation) {
  switch (g.state) {
    case "queued":
      return t("In line. The provider has not received this order yet.");
    case "submitted":
    case "dispatching":
      return t("Stopping checks does not cancel the provider’s work or guarantee a refund.");
    case "stopping":
      return t("Waiting for the original response. You may still be charged. Don’t order again.");
    case "paused":
      return g.can_resume
        ? t("The provider may still finish and charge. Checking this job again won’t place another order.")
        : t("Check the original provider account. This workspace cannot reconnect to that job.");
    case "done":
      return !g.charge && t("Check the provider’s bill for the final cost.");
    case "uncertain":
    case "cancelled":
    case "failed":
      return g.charge
        ? t("Check the provider for a result before ordering again.")
        : t("Check the provider’s bill before ordering again.");
  }
}

export function GenerationDetails({
  g,
  children,
  credits,
}: {
  g: Generation;
  children?: ReactNode;
  credits?: ReactNode;
}) {
  const cancel = useAction("content.generation_cancel", { quiet: true });
  const resume = useAction("content.generation_resume", { quiet: true });
  const can = useCan();
  const workspace = useWorkspace();
  const supported = useHas("content.generation_resume");
  const open = g.state === "queued" || g.state === "submitted" || g.state === "dispatching";
  const remote = g.quote.paid;
  const restart = g.state === "paused" && g.can_resume && supported && can("content.generation_resume");
  const check =
    remote &&
    g.state === "failed" &&
    !g.charge &&
    g.provider_job_id == null &&
    !!g.receipt_id &&
    can("receipts.get");
  const receipt = useOp("receipts.get", { id: g.receipt_id ?? "" }, { enabled: check, topics: ["receipts"] });
  const inactive = inactiveOrder(
    g,
    check && !receipt.error && receipt.data?.workspace_id === workspace.id ? receipt.data : undefined,
  );
  const message = remote && !inactive && orderNotice(g);
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 py-4">
      <div className="min-w-40 flex-1">
        <p className="line-clamp-2 font-medium wrap-anywhere">{g.prompt}</p>
        <p className="text-sm text-fg2 wrap-anywhere">
          {g.provider} · {g.model}
          {g.created_at != null && ` · ${date(g.created_at)} · ${clock(g.created_at)}`}
        </p>
        {g.provider_job_id && (
          <details className="mt-1 text-xs text-fg2">
            <summary className="cursor-pointer">{t("Provider job")}</summary>
            <code dir="ltr" className="select-all wrap-anywhere">
              {g.provider_job_id}
            </code>
          </details>
        )}
      </div>
      <GenerationPrice g={g} inactive={inactive} />
      <StateLabel state={g.state} words={generationWords} />
      <div className="flex flex-wrap gap-1.5 narrow:w-full">
        <PriceActions g={g} />
        {children}
        {open && can("content.generation_cancel") && (
          <Button size="sm" kind="ghost" busy={cancel.isPending} onClick={() => cancel.mutate({ id: g.id })}>
            {remote ? t("Stop waiting") : t("Cancel")}
          </Button>
        )}
        {restart && (
          <Button size="sm" busy={resume.isPending} onClick={() => resume.mutate({ id: g.id })}>
            {t("Resume checks")}
          </Button>
        )}
        {g.state === "done" && can("content.asset_get") && g.asset_ids.length > 0 && (
          <Outputs key={g.id} ids={g.asset_ids} />
        )}
      </div>
      {!inactive && credits && <div className="w-full text-sm">{credits}</div>}
      {(message || g.error) && (
        <div className="w-full space-y-1 rounded-lg bg-inner px-3 py-2 text-sm text-fg2 wrap-anywhere">
          {g.error && <p>{said(g.error)}</p>}
          {message && <p>{message}</p>}
        </div>
      )}
      {open && cancel.error && <ErrorNote error={cancel.error} />}
      {restart && resume.error && <ErrorNote error={resume.error} />}
    </div>
  );
}

function Outputs({ ids }: { ids: string[] }) {
  const [open, set] = useState(false);
  return (
    <>
      <Button size="sm" onClick={() => set(true)}>
        {t("Open results")}
      </Button>
      {open && (
        <Dialog open title={t("Generated files")} onOpenChange={set}>
          <div className="space-y-5">
            {[...new Set(ids)].map((id) => (
              <GeneratedFile key={id} id={id} />
            ))}
          </div>
        </Dialog>
      )}
    </>
  );
}

function GeneratedFile({ id }: { id: string }) {
  const a = useOp("content.asset_get", { id }, { topics: TOPICS });
  const can = useCan();
  return (
    <Load query={a}>
      {({ asset }) => (
        <div className="space-y-2">
          {can("content.asset_link") && ["image", "video", "audio"].includes(asset.kind) && (
            <Player asset={asset} />
          )}
          <div className="flex flex-wrap items-center gap-2">
            <span className="mr-auto text-sm font-medium break-all">{asset.name}</span>
            <Download id={id} name={asset.name} />
          </div>
        </div>
      )}
    </Load>
  );
}
