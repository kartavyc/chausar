import { useState } from "react";
import { approvalSummary } from "../content/media-approval";
import { MediaLimitEditor } from "../content/spend";
import type { GenerationSpend, Money } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Load } from "@/kit";
import { Link } from "@/shell/router";
import { formatSpendingAmount } from "./spending-limit-money";

export function MediaLimits({ workspace }: { workspace: string }) {
  const [edit, setEdit] = useState<GenerationSpend>();
  const query = useOp("content.spend", {}, { topics: ["content", "content_generations", "policies"] });
  return (
    <div className="space-y-2 border-t border-line pt-3 text-sm text-fg2">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <h3 className="font-semibold text-fg">{t("Paid media · {workspace}", { workspace })}</h3>
        {query.data?.revision && Array.isArray(query.data.ask_kinds) && (
          <Button size="sm" disabled={!!query.error || query.isFetching} onClick={() => setEdit(query.data)}>
            {t("Edit media approvals and limits")}
          </Button>
        )}
        <Link to="/content?view=generations" className="underline underline-offset-2">
          {t("Review media limits")}
        </Link>
      </div>
      {edit && (
        <MediaLimitEditor
          original={edit}
          stale={!!query.error || edit.revision !== query.data?.revision}
          close={() => {
            setEdit(undefined);
            void query.refetch();
          }}
        />
      )}
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Load query={query} rows={1}>
          {(report) => <MediaSummary report={report} />}
        </Load>
      )}
    </div>
  );
}

function MediaSummary({ report }: { report: GenerationSpend }) {
  const { open_limit, open_units, limit, always_ask, revision } = report;
  // Older engines may only report a per-run maximum. Missing counts are never zero.
  const hasOpen = Number.isSafeInteger(open_units) && open_units >= 0;
  return (
    <>
      <p>
        {!revision || typeof always_ask !== "boolean"
          ? t("Paid media approval settings are unavailable.")
          : approvalSummary(always_ask, report.ask_kinds)}
      </p>
      <div className="space-y-1 border-l-2 border-line pl-3 nums">
        <p className="font-medium text-fg">
          {!hasOpen
            ? t("Open picture and video count unavailable.")
            : open_limit == null
              ? t("Open paid pictures and videos in this workspace · {count}, no limit set", {
                  count: open_units,
                })
              : open_units >= open_limit
                ? t("Paid pictures and videos · {used} open · limit {limit} · no room for new orders", {
                    used: open_units,
                    limit: open_limit,
                  })
                : t("Paid pictures and videos · {used} open · limit {limit} · room for {left} more", {
                    left: open_limit - open_units,
                    used: open_units,
                    limit: open_limit,
                  })}
        </p>
        <p>
          {limit === 0
            ? t("Agents and workflows cannot order paid pictures or videos.")
            : t("Each agent or workflow run has a limit of {limit} paid pictures and videos in total.", {
                limit,
              })}
        </p>
        <p>{t("Your direct orders count only toward the workspace limit for open pictures and videos.")}</p>
      </div>
      <p>
        {t("Each provider charges its connected account directly.")}{" "}
        {report.outstanding > 0 && t("Pending or interrupted · {count}", { count: report.outstanding })}
      </p>
      {(report.actual.length > 0 ||
        report.estimates.length > 0 ||
        report.unpriced > 0 ||
        report.outstanding > 0) && (
        <details>
          <summary className="cursor-pointer font-medium text-fg">
            {t("Recorded charges and estimates")}
          </summary>
          <div className="mt-1 space-y-1 nums">
            <Amounts title={t("Provider and owner records")} amounts={report.actual} />
            <Amounts title={t("Estimates for finished work")} amounts={report.estimates} />
            {report.unpriced > 0 && (
              <p>{t("Finished without an estimate · {count}", { count: report.unpriced })}</p>
            )}
            {report.pending_estimates?.map((m) => (
              <p key={m.currency}>{t("Pending estimate · {amount}", { amount: formatSpendingAmount(m) })}</p>
            ))}
            {report.pending_unpriced > 0 && (
              <p>{t("Pending without an estimate · {count}", { count: report.pending_unpriced })}</p>
            )}
            <p>{t("Estimates exclude recorded charges. Pending jobs may still cost money.")}</p>
          </div>
        </details>
      )}
    </>
  );
}

function Amounts({ title, amounts }: { title: string; amounts: Money[] }) {
  if (!amounts.length) return null;
  return (
    <div className="flex flex-wrap justify-between gap-x-3">
      <span>{title}</span>
      <div>
        {amounts.map((m) => (
          <div key={m.currency}>{formatSpendingAmount(m)}</div>
        ))}
      </div>
    </div>
  );
}
