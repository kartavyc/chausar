import { useState } from "react";
import { useAction, useOp, type Output } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Field, List, Load, Row, Section, Select, Time } from "@/kit";
import { useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

const topics = ["calendar", "connections"];
export const reminderOps = [
  "calendar.private_reminders",
  "calendar.private_reminder_source",
  "calendar.refresh_private_reminders",
  "calendar.refresh_list",
  "connections.list",
] as const;

type Reminder = Output<"calendar.private_reminders">["reminders"][number];

export function useCalendarReminders(every = 15_000) {
  const owner = useOwner();
  return useOp("calendar.private_reminders", {}, { enabled: owner === true, topics, every });
}

export function MeetingReminderRows({ reminders }: { reminders: Reminder[] }) {
  return (
    <List>
      {reminders.map((reminder) => (
        <Row
          key={reminder.id}
          title={reminder.title || t("Untitled meeting")}
          meta={<Time at={reminder.starts_at} />}
        />
      ))}
    </List>
  );
}

export function CalendarReminderSettings() {
  const read = useCalendarReminders(2_000);
  const accounts = useOp("connections.list", {}, { topics });
  const [chosen, choose] = useState("");
  const reload = () => void read.refetch();
  const discover = useAction("calendar.refresh_list", { onSuccess: reload });
  const save = useAction("calendar.private_reminder_source", { onSuccess: reload });
  const refresh = useAction("calendar.refresh_private_reminders", { onSuccess: reload });
  const busy = discover.isPending || save.isPending || refresh.isPending;
  return (
    <div className="flex flex-col gap-5">
      <p className="text-sm text-fg2">
        {t("Choose calendars for the next two days. Reminders appear on Home when a meeting starts.")}
      </p>
      <Load query={accounts} rows={1}>
        {(all) => {
          const ready = all.filter(
            (row) =>
              (row.connector === "gcal" || row.connector === "outlook_calendar") &&
              row.state === "ready" &&
              !row.orphaned &&
              !row.belongs_to,
          );
          if (!ready.length)
            return (
              <Link to="/connections" className="self-start text-sm text-accent-text hover:underline">
                {t("Connect Google Calendar or Outlook")}
              </Link>
            );
          const account = ready.find((row) => row.id === chosen) ?? ready[0]!;
          return (
            <div className="flex flex-wrap items-end gap-3">
              {ready.length > 1 && (
                <Field label={t("Calendar account")}>
                  <Select
                    value={account.id}
                    onChange={choose}
                    options={ready.map((row) => ({ value: row.id, label: row.label }))}
                  />
                </Field>
              )}
              <Button
                busy={discover.isPending}
                disabled={busy}
                onClick={() => discover.mutate({ id: account.id })}
              >
                {t("Refresh calendar list")}
              </Button>
            </div>
          );
        }}
      </Load>
      <Load query={read} rows={1}>
        {({ calendars, reminders }) => {
          const upcoming = reminders.filter((item) => !item.due);
          const due = reminders.filter((item) => item.due);
          return (
            <>
              {calendars.length > 0 && (
                <Section
                  title={t("Calendars for reminders")}
                  aside={
                    calendars.some((row) => row.selected) && (
                      <Button
                        size="sm"
                        busy={refresh.isPending}
                        disabled={busy}
                        onClick={() => refresh.mutate({})}
                      >
                        {t("Refresh reminders")}
                      </Button>
                    )
                  }
                >
                  <List>
                    {calendars.map((row) => (
                      <Row
                        key={row.id}
                        title={
                          <Checkbox
                            label={row.name}
                            checked={row.selected}
                            disabled={busy || (!row.available && !row.selected)}
                            onChange={(enabled) => save.mutate({ calendar_id: row.id, enabled })}
                          />
                        }
                        sub={row.account}
                        meta={
                          row.issue === "access"
                            ? t("Calendar access is unavailable")
                            : row.issue === "connection"
                              ? t("Could not check this calendar")
                              : row.checking
                                ? t("Checking calendar")
                                : undefined
                        }
                      />
                    ))}
                  </List>
                </Section>
              )}
              {due.length > 0 && (
                <Section title={t("Meeting reminders due")}>
                  <MeetingReminderRows reminders={due} />
                </Section>
              )}
              {calendars.some((row) => row.selected) && (
                <Section title={t("Upcoming meeting reminders")}>
                  {upcoming.length > 0 ? (
                    <MeetingReminderRows reminders={upcoming} />
                  ) : (
                    <p className="text-sm text-fg2">{t("No upcoming meeting reminders")}</p>
                  )}
                </Section>
              )}
            </>
          );
        }}
      </Load>
    </div>
  );
}
