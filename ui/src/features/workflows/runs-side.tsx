import type { ScheduleSkip, WorkflowRunRow } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, List, Load, Row, StateLabel, Time, cost, duration } from "@/kit";
import { History } from "lucide-react";
import { useState } from "react";
import { go } from "@/shell/router";
import { Side } from "./side";
import { causeWords, inTheWay, runState, runWords, startPlace } from "./words";

/** What it did before. Choosing one shows it on the canvas. */
export function RunsSide({
  workflow,
  shown,
  onShow,
  onClose,
}: {
  workflow: string;
  shown: string | null;
  onShow: (run: string | null) => void;
  onClose: () => void;
}) {
  const [limit, setLimit] = useState(30);
  const runs = useOp(
    "workflows.runs",
    { workflow_id: workflow, include_skips: true, trials: true, limit },
    { topics: ["workflow_runs", "workflow_steps", "workflows"], keep: true },
  );
  return (
    <Side title={t("Runs")} onClose={onClose}>
      <SkippedTimes times={runs.data?.skipped} />
      <Load
        query={runs}
        isEmpty={(p) => !p.runs.length}
        empty={
          <Empty icon={History} title={t("It has not run yet")}>
            {t("Press Try it to see what it would do, without sending anything.")}
          </Empty>
        }
      >
        {(p) => (
          <>
            <List aria-label={t("Runs")}>
              {p.runs.map((r) => (
                <RunRow
                  key={r.id}
                  run={r}
                  selected={r.id === shown}
                  onOpen={() => onShow(r.id === shown ? null : r.id)}
                />
              ))}
            </List>
            {p.next && (
              <Button
                kind="ghost"
                size="sm"
                className="mt-2"
                onClick={() =>
                  limit < 200
                    ? setLimit(Math.min(200, limit + 50))
                    : go(`/workflows/runs?workflow=${workflow}&trials=1&before=${p.next}`)
                }
              >
                {t("Show older ones")}
              </Button>
            )}
          </>
        )}
      </Load>
    </Side>
  );
}
export function SkippedTimes({ times }: { times?: ScheduleSkip[] }) {
  if (!times?.length) return null;
  const why = (s: ScheduleSkip) => {
    switch (s.reason) {
      case "late":
        return t("The scheduled time had passed.");
      case "busy":
        return t("An earlier run was still open.");
      case "rate_limit":
        return t("Too many starts in one minute.");
    }
  };
  return (
    <details className="mb-3 rounded-lg border border-line p-3">
      <summary className="cursor-pointer font-medium">{t("Recently skipped times")}</summary>
      <ul className="mt-2 grid gap-2 text-sm">
        {times.map((s, i) => (
          <li className="flex flex-wrap justify-between gap-x-3" key={s.at + "-" + i}>
            <span>{why(s)}</span>
            <Time className="text-mute" at={s.at} />
          </li>
        ))}
      </ul>
    </details>
  );
}
export function RunRow({
  run: r,
  named,
  details,
  ...rest
}: {
  run: WorkflowRunRow;
  named?: boolean;
  details?: boolean;
  selected?: boolean;
  onOpen?: () => void;
  to?: string;
}) {
  const wait = r.waits[0];
  const cause = r.mode === "dry" ? t("Trial, nothing was sent") : causeWords(r.cause, r.via);
  const reason =
    r.state === "failed" && wait?.kind === "receipt"
      ? t("Check this action before continuing the run.")
      : (r.error?.message ?? (r.state === "waiting" && wait ? inTheWay(wait) : undefined));
  return (
    <Row
      title={named ? r.title : <Time at={r.created_at} />}
      sub={
        <>
          <span className="block whitespace-normal wrap-anywhere">
            {cause}
            {r.started_at != null && <> · {startPlace(r.started_on)}</>}
          </span>
          {reason}
        </>
      }
      meta={
        <>
          {r.finished_at && r.started_at && (!named || details) ? (
            <span>{duration(r.finished_at - r.started_at)}</span>
          ) : null}
          {details && r.cost_micros > 0 && <span>{cost(r.cost_micros)}</span>}
          {named && <Time at={r.created_at} />}
          <StateLabel state={runState(r)} words={runWords} />
        </>
      }
      stack
      {...rest}
    />
  );
}
