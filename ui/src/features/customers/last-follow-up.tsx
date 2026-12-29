import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { TOPICS } from "../outreach/words";

/** Outreach includes uncertain and bounced attempts in last_sent_on. Never
 * describe the date as proof of sending, receipt or a completed follow-up. */
export function LastFollowUp({ id }: { id: string }) {
  const can = useCan();
  const available = useHas("outreach.about") && can("outreach.about");
  const source = useHas("outreach.get") && can("outreach.get");
  const q = useOp(
    "outreach.about",
    { type: "customer", id, purpose: "follow_up" },
    {
      enabled: available,
      topics: [...TOPICS, "receipts", "privacy", "devices"],
    },
  );
  if (!available) return null;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  const day = q.data?.last_sent_on;
  const last = q.data?.sequences
    .filter((s) => s.purpose === "follow_up" && s.last_sent_at != null)
    .sort((a, b) => Number(b.last_sent_at) - Number(a.last_sent_at))[0];
  const when = day && date(Date.parse(day + "T00:00:00Z"), { year: true, timeZone: "UTC" });
  return (
    <div className="flex flex-wrap justify-between gap-x-2 text-sm">
      <span className="text-fg2">{t("Last follow-up attempt")}</span>
      {when && source && last ? (
        <button
          type="button"
          className="rounded-sm text-link underline-offset-4 hover:underline"
          onClick={() => openPanel("sequence", last.id)}
        >
          {when}
        </button>
      ) : (
        <span>{when || (q.data ? t("None recorded in Outreach") : t("Checking"))}</span>
      )}
    </div>
  );
}
