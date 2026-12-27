import { ChevronLeft, ChevronRight } from "lucide-react";
import { useMemo, useState } from "react";
import type { CalendarEvent, Slot } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  Empty,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Page,
  Row,
  Section,
  Segmented,
  Time,
  dayLabel,
} from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { AttendanceDialog } from "./attendance";
import { BookingCheck, useBookingChecks } from "./booking";
import { FreeTime, MoveEvent, local } from "./free";
import { CalendarReminderSettings, reminderOps } from "./reminders";

const DAY = 86_400_000;
const TOPICS = ["calendar", "cal_events", "connections"];

function weekStart(at: number): number {
  const d = new Date(at);
  d.setHours(0, 0, 0, 0);
  const back = (d.getDay() + 6) % 7; // Monday first.
  return d.getTime() - back * DAY;
}
const hm = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

export default function CalendarScreen() {
  const [view, setView] = useQueryValue("view");
  const [at, setAt] = useQueryValue("week");
  const [reminders, setReminders] = useQueryValue("reminders");
  const [booking, setBooking] = useState<{ slot?: Slot } | null>(null);
  const [finding, setFinding] = useState(false);
  const [attendance, setAttendance] = useState<true | CalendarEvent>();
  const owner = useOwner();
  const hasReminders = useHasAll(reminderOps);
  const hasAttendance = useHasAll([
    "calendar.attendance_settings",
    "calendar.attendance_history",
    "calendar.attendance_rule",
    "calendar.attendance_review",
    "calendar.attendance_authorize",
  ]);
  const pickAttendance = owner && hasAttendance ? (event: CalendarEvent) => setAttendance(event) : undefined;
  // Today, fixed for this visit so the week does not shift while it is open.
  const [today] = useState(() => weekStart(Date.now()));
  const from = at ? weekStart(Number(at)) : today;
  const shown = view === "agenda" ? "agenda" : "week";
  const range = shown === "week" ? { from, to: from + 7 * DAY } : { from: today, to: today + 28 * DAY };
  const events = useOp("calendar.events", range, { topics: TOPICS });
  return (
    <Page
      title={t("Calendar")}
      width="full"
      actions={
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => setFinding(true)}>{t("Find free time")}</Button>
          <Button kind="primary" onClick={() => setBooking({})}>
            {t("Book time")}
          </Button>
        </div>
      }
      tools={
        <>
          <div className="flex flex-wrap items-center gap-2">
            <Segmented
              label={t("Show")}
              value={shown}
              onChange={(v) => setView(v === "week" ? null : v)}
              options={[
                { value: "week", label: t("Week") },
                { value: "agenda", label: t("Agenda") },
              ]}
            />
            {shown === "week" && (
              <>
                <IconButton
                  icon={ChevronLeft}
                  size="sm"
                  kind="plain"
                  label={t("Previous week")}
                  onClick={() => setAt(String(from - 7 * DAY))}
                />
                <Button size="sm" onClick={() => setAt(null)}>
                  {t("This week")}
                </Button>
                <IconButton
                  icon={ChevronRight}
                  size="sm"
                  kind="plain"
                  label={t("Next week")}
                  onClick={() => setAt(String(from + 7 * DAY))}
                />
              </>
            )}
          </div>
          {owner && hasReminders && (
            <Button onClick={() => setReminders("1")}>{t("Private meeting reminders")}</Button>
          )}
          {pickAttendance && <Button onClick={() => setAttendance(true)}>{t("Meeting attendance")}</Button>}
        </>
      }
    >
      <Load query={events}>
        {(list) =>
          shown === "week" ? (
            <Week from={from} list={list} attendance={pickAttendance} />
          ) : (
            <Agenda list={list} attendance={pickAttendance} />
          )
        }
      </Load>
      {finding && (
        <FreeTime
          onClose={() => setFinding(false)}
          onPick={(slot) => {
            setFinding(false);
            setBooking({ slot });
          }}
        />
      )}
      {booking && <Book slot={booking.slot} onClose={() => setBooking(null)} />}
      {reminders === "1" && owner && hasReminders && (
        <Dialog
          open
          width="lg"
          title={t("Private meeting reminders")}
          onOpenChange={(open) => !open && setReminders(null)}
        >
          <CalendarReminderSettings />
        </Dialog>
      )}
      {attendance && (
        <AttendanceDialog
          event={attendance === true ? undefined : attendance}
          close={() => setAttendance(undefined)}
        />
      )}
    </Page>
  );
}

type PickAttendance = (event: CalendarEvent) => void;

function Week({
  from,
  list,
  attendance,
}: {
  from: number;
  list: CalendarEvent[];
  attendance?: PickAttendance;
}) {
  const days = useMemo(
    () =>
      Array.from({ length: 7 }, (_, i) => ({
        start: from + i * DAY,
        items: list.filter((e) => e.start_at < from + (i + 1) * DAY && e.end_at > from + i * DAY),
      })),
    [from, list],
  );
  return (
    <div className="grid grid-cols-1 gap-3 md:grid-cols-7">
      {days.map((d) => (
        <section
          key={d.start}
          aria-label={dayLabel(d.start)}
          className="rounded-lg border border-line p-2 md:min-h-40"
        >
          <h3 className="mb-2 text-sm font-medium text-fg2">{dayLabel(d.start)}</h3>
          <ul className="flex flex-col gap-1.5">
            {d.items.map((e) => (
              <EventChip key={e.id} e={e} attendance={attendance} />
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}

function EventChip({ e, attendance }: { e: CalendarEvent; attendance?: PickAttendance }) {
  const cancel = useAction("calendar.cancel");
  const mayMove = useMay("calendar.move");
  const mayCancel = useMay("calendar.cancel");
  const [moving, setMoving] = useState(false);
  return (
    <li className="rounded-md bg-inner px-2 py-1.5 text-sm">
      <p className="truncate font-medium">{e.title}</p>
      <p className="nums text-xs text-mute">
        {e.all_day ? t("All day") : t("{start} to {end}", { start: hm(e.start_at), end: hm(e.end_at) })}
      </p>
      {!e.origin.startsWith("key:managed:") && (mayMove || mayCancel) && (
        <div className="mt-1 flex flex-wrap gap-x-2 gap-y-1 text-xs">
          {mayMove && (
            <button type="button" className="text-link" onClick={() => setMoving(true)}>
              {t("Move")}
            </button>
          )}
          {mayCancel && (
            <button type="button" className="text-link" onClick={() => cancel.mutate({ id: e.id })}>
              {t("Cancel event")}
            </button>
          )}
        </div>
      )}
      {e.external_id && attendance && (
        <Button size="sm" kind="ghost" onClick={() => attendance(e)}>
          {t("Attendance")}
        </Button>
      )}
      {moving && <MoveEvent e={e} onClose={() => setMoving(false)} />}
    </li>
  );
}

function Agenda({ list, attendance }: { list: CalendarEvent[]; attendance?: PickAttendance }) {
  if (list.length === 0) return <Empty title={t("Nothing booked in the next four weeks")} />;
  const days = [...Map.groupBy(list, (e) => dayLabel(e.start_at))];
  return (
    <>
      {days.map(([day, items]) => (
        <Section key={day} title={day}>
          <List>
            {Array.from({ length: Math.ceil(items.length / 100) }, (_, n) => (
              <AgendaRows key={n} items={items.slice(n * 100, (n + 1) * 100)} attendance={attendance} />
            ))}
          </List>
        </Section>
      ))}
    </>
  );
}

function AgendaRows({ items, attendance }: { items: CalendarEvent[]; attendance?: PickAttendance }) {
  const checks = useBookingChecks(items.filter((e) => e.external_id).map((e) => e.id));
  return items.map((e) => (
    <Row
      key={e.id}
      title={e.title}
      stack
      sub={[e.location, e.attendees.join(", ")].filter(Boolean).join(" · ")}
      meta={e.all_day ? t("All day") : <Time at={e.start_at} clock />}
    >
      {e.external_id && <BookingCheck id={e.id} checks={checks} />}
      {e.external_id && attendance && (
        <Button size="sm" kind="ghost" onClick={() => attendance(e)}>
          {t("Attendance")}
        </Button>
      )}
    </Row>
  ));
}

function Book({ slot, onClose }: { slot?: Slot; onClose: () => void }) {
  const [title, setTitle] = useState("");
  const [when, setWhen] = useState(slot ? local(slot.start_at) : "");
  const [minutes, setMinutes] = useState(
    slot ? String(Math.round((slot.end_at - slot.start_at) / 60_000)) : "30",
  );
  const [anyway, setAnyway] = useState(false);
  const [key] = useState(() => crypto.randomUUID());
  const book = useAction("calendar.book", { onSuccess: onClose });
  const start = when ? new Date(when).getTime() : NaN;
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("Book time")}>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          book.mutate({
            title,
            start_at: start,
            duration_minutes: Number(minutes),
            key,
            allow_conflict: anyway,
          });
        }}
      >
        <Field label={t("What")}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label={t("When")}>
          <Input type="datetime-local" value={when} onChange={(e) => setWhen(e.target.value)} />
        </Field>
        <Field label={t("Minutes")}>
          <Input
            type="number"
            min={5}
            step={5}
            value={minutes}
            onChange={(e) => setMinutes(e.target.value)}
          />
        </Field>
        {book.error?.code === "conflict" && (
          <Checkbox checked={anyway} onChange={setAnyway} label={t("Book it anyway")} />
        )}
        <Button
          kind="primary"
          type="submit"
          busy={book.isPending}
          why={title.trim() && !Number.isNaN(start) ? undefined : t("Give it a title and a time")}
        >
          {t("Book")}
        </Button>
      </form>
    </Dialog>
  );
}
