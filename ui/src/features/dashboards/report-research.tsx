import { useState } from "react";
import type { Object as RecordRow } from "@/contracts";
import { useCall, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useCan } from "@/shell/role";
import { type Citation, workspaceDay } from "./report-starters";

export const researchLimit = 5;

export function evidenceDate(r: RecordRow, timeZone: string) {
  const captured = typeof r.fields.captured_at === "number" ? r.fields.captured_at : undefined;
  // Keep the exact public date and clock verifiable in either language.
  const at = captured ?? r.updated_at;
  const clock = new Intl.DateTimeFormat("en-GB", {
    timeZone,
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(at);
  const date = workspaceDay(timeZone, at) + " " + clock;
  return captured === undefined ? t("Updated on {date}", { date }) : t("Captured on {date}", { date });
}

export function researchCitation(r: RecordRow, timeZone: string): Citation {
  return {
    key: r.id,
    version: r.version,
    text: [t("Saved evidence"), r.title || t("Untitled"), evidenceDate(r, timeZone), timeZone].join(" · "),
  };
}

type Review = { item: Citation; latest?: Citation };

// The engine checks these identities with the write. Only fetch a
// replacement after a conflict, and never switch the owner's source silently.
export function useResearchCheck(records: Citation[] = []) {
  const call = useCall();
  const { id, timezone } = useWorkspace();
  const can = useCan();
  const ops = ["objects.get", "objects.query", "objects.type_get"] as const;
  const allowed = useHasAll(ops) && ops.every(can);
  const [review, set] = useState<Review>();
  const unavailable = records.length > 0 && !allowed;
  const issue: Review | undefined = unavailable
    ? { item: records[0]! }
    : review && records.includes(review.item)
      ? review
      : undefined;
  const check = records.length
    ? records.map(({ key, version }) => ({ id: key, version: version ?? 0 }))
    : undefined;
  async function showChange(signal: AbortSignal) {
    for (const item of records) {
      if (signal.aborted) return false;
      const r = allowed
        ? await call("objects.get", { id: item.key }, signal).catch(() => undefined)
        : undefined;
      if (signal.aborted) return false;
      const latest =
        r &&
        r.workspace_id === id &&
        r.id === item.key &&
        r.type === "evidence" &&
        !r.archived &&
        !r.merged_into
          ? researchCitation(r, timezone)
          : undefined;
      if (!latest || latest.version !== item.version || latest.text !== item.text) {
        set({ item, latest });
        return true;
      }
    }
    set(undefined);
    return false;
  }
  return { check, showChange, issue, allowed, unavailable };
}

export function ResearchReview({
  check,
  replace,
}: {
  check: ReturnType<typeof useResearchCheck>;
  replace: (item: Citation, latest?: Citation) => void;
}) {
  if (!check.issue) return null;
  const { item, latest } = check.issue;
  return (
    <div role="alert" className="space-y-2 rounded-md bg-wait-soft p-3 text-sm wrap-anywhere">
      <bdi className="block">{item.text}</bdi>
      {latest && check.allowed ? (
        <>
          <p>{t("This saved source changed. Check your finding before using the new version.")}</p>
          <bdi className="block">{latest.text}</bdi>
          <Button size="sm" onClick={() => replace(item, latest)}>
            {t("Use updated source")}
          </Button>
        </>
      ) : (
        <p>{t("This source is unavailable. Remove it or try previewing again.")}</p>
      )}
      <Button size="sm" onClick={() => replace(item)}>
        {t("Remove from report")}
      </Button>
    </div>
  );
}
