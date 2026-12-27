import { CalendarCheck } from "lucide-react";
import type { BookingObservation, BookingStatus, Interview } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Time, clock, daysBetween, date } from "@/kit";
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

type Review = Interview["calendar_review"];

export function InterviewCheck({ id, review }: { id: string; review: Review }) {
  const checks = useBookingChecks([id]);
  return <BookingCheck key={id} id={id} checks={checks} review={review} interview />;
}

export function BookingCheck({
  id,
  checks,
  review,
  interview,
}: {
  id: string;
  checks: ReturnType<typeof useBookingChecks>;
  review?: Review;
  interview?: boolean;
}) {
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
    <div
      className={
        interview
          ? "my-2 flex flex-col-reverse items-start gap-2 text-sm wrap-anywhere"
          : "mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm wrap-anywhere"
      }
    >
      {version && (
        <Button
          size="sm"
          disabled={check.isPending}
          onClick={() => check.mutate({ id, version }, { onSettled: () => void checks.refetch() })}
        >
          <CalendarCheck size={15} aria-hidden />
          {check.isPending ? t("Checking…") : interview && row.last ? t("Check again") : t("Check booking")}
        </Button>
      )}
      <div className={interview ? "min-w-0 text-fg2" : "min-w-0 flex-1 basis-52 text-fg2"} role="status">
        {review && <Earlier review={review} last={row.last} />}
        {!version ? (
          t("Check the original account and refresh the calendar list.")
        ) : check.error ? (
          t("Couldn’t verify this booking. Check the original calendar before trying again.")
        ) : (
          <LastCheck row={row} review={review} />
        )}
      </div>
    </div>
  );
}

// A sync can invalidate the saved comparison. A subsequent change to guests
// or access does not settle an earlier conflict about the interview itself.
function Earlier({ review, last }: { review: NonNullable<Review>; last: BookingStatus["last"] }) {
  const line =
    review === "cancelled" && last?.finding !== "cancelled"
      ? t("The calendar previously reported a cancellation.")
      : review === "moved" && !last?.all_day && last?.moved_start == null
        ? t("The calendar previously showed a different time.")
        : review === "guests" && !last?.guests_changed
          ? t("The guest list changed.")
          : review === "details" && !last?.details_changed
            ? t("Other event details changed.")
            : review === "unavailable" && last?.finding !== "unavailable"
              ? t("The event was unavailable at an earlier check.")
              : null;
  return line && <p className="font-medium text-fg">{line}</p>;
}

function LastCheck({ row, review }: { row: BookingStatus; review?: Review }) {
  const last = row.last;
  const warning = row.saved_mismatch || (last && last.finding !== "matches");
  return (
    <>
      {last && (
        <p className="text-xs text-mute">
          {t("Last checked")} · <Time at={last.checked_at} />
        </p>
      )}
      {row.saved_mismatch && !last && (!review || review === "recheck") && (
        <p className="font-medium text-fg">
          {t("The saved calendar entry differs from the confirmed interview.")}
        </p>
      )}
      {last && !(review && last.finding === "matches") && <Finding last={last} />}
      {review === "recheck" && !warning && <p>{t("Check this booking again on the original calendar.")}</p>}
      {!review &&
        !last &&
        !warning &&
        t("Reads one event on the original calendar. The booking stays unchanged.")}
      {!review && warning && last?.finding !== "matches" && (
        <p>{t("Check with the organiser before changing plans. The booking stays unchanged.")}</p>
      )}
    </>
  );
}

/** Both the agreed time and the calendar observation use the same device
 * zone. Show both offsets if a meeting crosses a daylight saving change. */
export function bookingTime(start: number, end: number) {
  const fmt = new Intl.DateTimeFormat("en-IN", { timeZoneName: "short" });
  const zone = (value: number) =>
    fmt.formatToParts(value).find((p) => p.type === "timeZoneName")?.value ?? fmt.resolvedOptions().timeZone;
  const at = (value: number) => date(value) + ", " + clock(value);
  const first = zone(start),
    last = zone(end);
  return t("{start} to {end} ({zone})", {
    start: first === last ? at(start) : at(start) + " (" + first + ")",
    end: daysBetween(start, end) === 0 ? clock(end) : at(end),
    zone: last,
  });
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
          {t("Calendar time · {time}", { time: bookingTime(last.moved_start, last.moved_end) })}
        </p>
      )}
      {last.guests_changed && <p>{t("The guest list changed.")}</p>}
      {last.details_changed && !last.all_day && <p>{t("Other event details changed.")}</p>}
    </>
  );
}
