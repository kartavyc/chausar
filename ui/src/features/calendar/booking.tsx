import { CalendarCheck } from "lucide-react";
import type { BookingObservation, BookingStatus } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Time, clock, daysBetween, full } from "@/kit";
import { useOwner } from "@/shell/role";

// Only this local read runs when opening the agenda or an interview.
// Every provider request needs a click, even if a previous check failed.
export function useBookingChecks(ids: string[]) {
  const owner = useOwner();
  const supported = useHasAll(["calendar.booking_status", "calendar.check_booking"]);
  const enabled = !!owner && supported && ids.length > 0;
  const q = useOp(
    "calendar.booking_status",
    { ids },
    {
      enabled,
      topics: ["calendar", "cal_events", "connections", "careers_interviews"],
    },
  );
  return enabled ? q : null;
}

export function InterviewCheck({ id }: { id: string }) {
  const checks = useBookingChecks([id]);
  return <BookingCheck key={id} id={id} checks={checks} />;
}

export function BookingCheck({ id, checks }: { id: string; checks: ReturnType<typeof useBookingChecks> }) {
  const check = useAction("calendar.check_booking", { quiet: true });
  if (!checks) return null;
  const row = checks.data?.find((item) => item.id === id);
  const version = row?.version;
  if (checks.error)
    return (
      <div className="flex flex-wrap items-center gap-2 text-sm text-fg2">
        {t("Couldn’t load this booking.")}
        <Button size="sm" onClick={() => void checks.refetch()}>
          {t("Try again")}
        </Button>
      </div>
    );
  if (!row) return null;
  return (
    <div className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm wrap-anywhere">
      {version && (
        <Button
          size="sm"
          disabled={check.isPending}
          onClick={() => check.mutate({ id, version }, { onSettled: () => void checks.refetch() })}
        >
          <CalendarCheck size={15} aria-hidden />
          {check.isPending ? t("Checking…") : t("Check booking")}
        </Button>
      )}
      <div className="min-w-0 flex-1 basis-52 text-fg2" role="status">
        {!version ? (
          t("Check the original account and refresh the calendar list.")
        ) : check.error ? (
          t("Couldn’t verify this booking. Check the original calendar before trying again.")
        ) : (
          <LastCheck row={row} />
        )}
      </div>
    </div>
  );
}

function LastCheck({ row }: { row: BookingStatus }) {
  const last = row.last;
  const warning = row.saved_mismatch || (last && last.finding !== "matches");
  return (
    <>
      {last && (
        <p className="text-xs text-mute">
          {t("Last checked")} · <Time at={last.checked_at} />
        </p>
      )}
      {row.saved_mismatch && (
        <p className="font-medium text-fg">
          {t("The saved calendar entry differs from the confirmed interview.")}
        </p>
      )}
      {last ? (
        <Finding last={last} />
      ) : (
        !warning && t("Reads one event on the original calendar. Nothing changes.")
      )}
      {warning && <p>{t("Check with the organiser before changing plans. Nothing was updated.")}</p>}
    </>
  );
}

function Finding({ last }: { last: BookingObservation }) {
  if (last.finding === "cancelled")
    return <p className="font-medium text-fg">{t("Cancelled on the original calendar")}</p>;
  if (last.finding === "unavailable")
    return <p>{t("Event unavailable. It may have moved or access may have changed.")}</p>;
  if (last.finding === "matches") return <p>{t("Time, guests and details matched at the last check.")}</p>;
  return (
    <>
      {last.all_day && (
        <p className="font-medium text-fg">{t("All-day event. Check the date on the original calendar.")}</p>
      )}
      {last.moved_start != null && last.moved_end != null && (
        <p className="font-medium text-fg">
          {t("Calendar time · {start} to {end} ({zone})", {
            start: full(last.moved_start),
            end:
              daysBetween(last.moved_start, last.moved_end) === 0
                ? clock(last.moved_end)
                : full(last.moved_end),
            zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
          })}
        </p>
      )}
      {last.guests_changed && <p>{t("The guest list changed.")}</p>}
      {last.details_changed && !last.all_day && <p>{t("Other event details changed.")}</p>}
    </>
  );
}
