import { InterviewCheck } from "@/features/calendar/booking";
import { useState } from "react";
import type { Connection, DirectCalendar, Interview, InterviewCalendar } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Load, Select } from "@/kit";
import { Link } from "@/shell/router";
import { useCan, useOwner } from "@/shell/role";

function label(cal: DirectCalendar) {
  return [
    cal.name,
    cal.connector === "gcal" ? t("Google Calendar") : t("Outlook Calendar"),
    cal.account,
  ].join(" · ");
}

// Discovery reads only calendar names and access on the chosen account.
// A saved destination never turns into a different account on reconnect.
export function InterviewCalendarSetup({ accounts }: { accounts: Connection[] }) {
  const can = useCan();
  const ws = useWorkspace().id;
  const q = useOp(
    "careers.interview_calendar",
    {},
    { enabled: can("careers.interview_calendar"), topics: ["calendar", "connections", "careers_settings"] },
  );
  if (!can("careers.interview_calendar")) return null;
  return (
    <Load query={q}>
      {(settings) => (
        <CalendarChoice
          key={[ws, settings.selected?.fingerprint].join(":")}
          settings={settings}
          accounts={accounts}
          refresh={() => void q.refetch()}
        />
      )}
    </Load>
  );
}

function CalendarChoice({
  settings: { selected, calendars },
  accounts,
  refresh,
}: {
  settings: InterviewCalendar;
  accounts: Connection[];
  refresh: () => void;
}) {
  const can = useCan();
  const saved = selected?.fingerprint ?? "local";
  const [choice, setChoice] = useState(saved);
  const save = useAction("careers.interview_calendar_save", { quiet: true, onSuccess: refresh });
  const discover = useAction("calendar.refresh_list", { quiet: true, onSuccess: refresh });
  const ready = accounts.filter(
    (a) => a.state === "ready" && !a.belongs_to && !a.orphaned && a.account?.id.trim(),
  );
  const missing = selected && !calendars.some((c) => c.fingerprint === saved);
  const target = calendars.find((c) => c.fingerprint === choice);
  const valid = choice === "local" || !!target;
  const busy = save.isPending || discover.isPending;
  return (
    <section className="space-y-2 border-t border-line pt-3">
      <h3 className="font-medium wrap-anywhere">
        {selected
          ? t("Interview calendar · {name}", { name: label(selected) })
          : t("Interview calendar · Chausar")}
      </h3>
      {!selected && (
        <p className="text-fg2">
          {t(
            "Confirmed interviews go into Chausar’s calendar. Linking another calendar does not copy interviews there.",
          )}
        </p>
      )}
      {missing && (
        <p role="alert">
          {t(
            "The saved calendar is unavailable. Reconnect it and refresh the list. Chausar won’t switch calendars on its own.",
          )}
        </p>
      )}
      {ready.length > 0 && can("calendar.refresh_list") && (
        <div className="flex flex-wrap gap-2">
          {ready.map((account) => (
            <Button
              key={account.id}
              size="sm"
              disabled={busy}
              onClick={() => discover.mutate({ id: account.id })}
            >
              {t("Refresh calendars for {account}", {
                account:
                  account.account?.email || account.label || account.account?.name || account.connector,
              })}
            </Button>
          ))}
        </div>
      )}
      {discover.error && <ErrorNote error={discover.error} />}
      {!calendars.length && ready.length > 0 && (
        <p className="text-fg2" role="status">
          {discover.isSuccess
            ? t("No writable calendar found. Check your account permissions.")
            : t("Refresh the list to find calendars you can write to.")}
        </p>
      )}
      {(!!selected || calendars.length > 0) && can("careers.interview_calendar_save") && (
        <>
          <Field label={t("Calendar for new confirmations")}>
            <Select
              value={valid || choice === saved ? choice : undefined}
              disabled={busy}
              onChange={setChoice}
              options={[
                { value: "local", label: t("Chausar") },
                ...(missing ? [{ value: saved, label: label(selected), disabled: true }] : []),
                ...calendars.map((c) => ({ value: c.fingerprint, label: label(c) })),
              ]}
            />
          </Field>
          {target && (
            <p className="text-fg2">
              {t(
                "After approval, the calendar gets the time and the title “Interview”. People with access may see them. No guests are invited.",
              )}
            </p>
          )}
          {choice !== saved && valid && (
            <>
              <p className="wrap-anywhere">
                {t(
                  "Use {calendar} for new confirmations. Previously confirmed interviews stay on their original calendar, even when moved.",
                  { calendar: target ? label(target) : t("Chausar") },
                )}
              </p>
              <Button kind="primary" size="sm" disabled={busy} onClick={() => save.mutate({ choice })}>
                {t("Use this calendar")}
              </Button>
            </>
          )}
          {save.error && <ErrorNote error={save.error} />}
        </>
      )}
    </section>
  );
}

export function CalendarStatus({ i }: { i: Interview }) {
  const owner = useOwner();
  const can = useCan();
  const retry = useAction("careers.interview_calendar_retry", { quiet: true });
  const removing = i.state === "cancelled" || i.state === "rescheduled";
  const pending = removing ? !!i.calendar_event : i.state === "confirmed" && !i.calendar_event;
  if (!i.calendar_error && !pending && !i.calendar_event) return null;
  const calendar = i.calendar_name ?? t("Chausar");
  return (
    <div className="space-y-1 rounded-md border border-line p-3 text-sm wrap-anywhere">
      <p className="font-medium">
        {pending || i.calendar_error || i.calendar_name
          ? t("Interview calendar · {name}", { name: calendar })
          : t("Booked on {calendar}", { calendar })}
      </p>
      {owner && i.calendar_name && i.calendar_event && !removing && (
        <InterviewCheck id={i.calendar_event} review={i.calendar_review} />
      )}
      {i.calendar_review && (
        <p className="text-fg2">
          {owner
            ? t(
                "Ask the organiser what changed. If the original booking is back, check it again to include it in the total.",
              )
            : t("Ask the owner to check the original booking with the organiser.")}
        </p>
      )}
      {i.calendar_error ? (
        <p role="alert">{said(i.calendar_error)}</p>
      ) : (
        pending && (
          <p>
            {removing
              ? t("Removal is pending. Check the original calendar before making other plans.")
              : t("Waiting for the calendar entry. The time is not reserved there yet.")}
          </p>
        )
      )}
      {pending && i.calendar_error && owner && can("careers.interview_calendar_retry") && (
        <Button size="sm" disabled={retry.isPending} onClick={() => retry.mutate({ id: i.id })}>
          {t("Retry calendar update")}
        </Button>
      )}
      {pending && !i.calendar_error && i.calendar_name && owner && can("approvals.list") && (
        <Link className="underline" to="/approvals">
          {t("Check approvals")}
        </Link>
      )}
      {retry.error && <ErrorNote error={retry.error} />}
    </div>
  );
}
