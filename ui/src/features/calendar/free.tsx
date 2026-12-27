import { useState } from "react";
import type { CalendarEvent, Slot } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  Empty,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Select,
  dayLabel,
} from "@/kit";

const DAY = 86_400_000;
const hm = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
/** The value a `datetime-local` field takes, in this computer's time. */
export const local = (ms: number) => {
  const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return d.toISOString().slice(0, 16);
};

/** Open times of a given length across the calendars, and a way to book one. */
export function FreeTime({ onClose, onPick }: { onClose: () => void; onPick: (slot: Slot) => void }) {
  const [minutes, setMinutes] = useState("30");
  const [days, setDays] = useState("7");
  const [start, setStart] = useState("09:00");
  const [end, setEnd] = useState("18:00");
  const [weekends, setWeekends] = useState(false);
  // Fixed when the dialog opens, so the answer does not shift under the person.
  const [from] = useState(() => Date.now());
  const n = Number(minutes);
  const ok = Number.isInteger(n) && n >= 5 && n <= 480 && start < end;
  const found = useOp(
    "calendar.free",
    {
      from,
      to: from + Number(days) * DAY,
      duration_minutes: ok ? n : 30,
      day_start: start,
      day_end: end,
      weekends,
      limit: 80,
    },
    { topics: ["calendar", "cal_events"], enabled: ok, keep: true },
  );
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("Find free time")} width="lg">
      <div className="flex flex-col gap-4">
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
          <Field label={t("Minutes")}>
            <Input
              type="number"
              min={5}
              max={480}
              step={5}
              value={minutes}
              onChange={(e) => setMinutes(e.target.value)}
            />
          </Field>
          <Field label={t("Look at")}>
            <Select
              value={days}
              onChange={setDays}
              options={[
                { value: "7", label: t("The next 7 days") },
                { value: "14", label: t("The next 14 days") },
                { value: "28", label: t("The next 28 days") },
              ]}
            />
          </Field>
          <Field label={t("Day starts")}>
            <Input type="time" value={start} onChange={(e) => setStart(e.target.value)} />
          </Field>
          <Field label={t("Day ends")}>
            <Input type="time" value={end} onChange={(e) => setEnd(e.target.value)} />
          </Field>
        </div>
        <Checkbox checked={weekends} onChange={setWeekends} label={t("Include weekends")} />
        {!ok ? (
          <p className="text-fg2">
            {t("Give a length from 5 to 480 minutes, and a day that ends after it starts.")}
          </p>
        ) : (
          <Load
            query={found}
            rows={3}
            empty={<Empty title={t("Nothing free in that time")} />}
            isEmpty={(v) => v.length === 0}
          >
            {(slots) => (
              // A few from each day, so the first day does not use up the list.
              <div className="flex flex-col gap-4">
                {[...Map.groupBy(slots, (s) => dayLabel(s.start_at))].slice(0, 6).map(([day, list]) => (
                  <Section key={day} title={day}>
                    <List>
                      {list.slice(0, 3).map((s) => (
                        <Row
                          key={s.start_at}
                          title={t("{start} to {end}", { start: hm(s.start_at), end: hm(s.end_at) })}
                          showActions
                          actions={
                            <Button size="sm" onClick={() => onPick(s)}>
                              {t("Book this")}
                            </Button>
                          }
                        />
                      ))}
                    </List>
                  </Section>
                ))}
              </div>
            )}
          </Load>
        )}
      </div>
    </Dialog>
  );
}

/** A new time for an event. Guests, if it has any, are told. */
export function MoveEvent({ e, onClose }: { e: CalendarEvent; onClose: () => void }) {
  const [when, setWhen] = useState(local(e.start_at));
  const [anyway, setAnyway] = useState(false);
  const move = useAction("calendar.move", { onSuccess: onClose });
  const start = when ? new Date(when).getTime() : NaN;
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("Move {title}", { title: e.title })}>
      <form
        className="flex flex-col gap-4"
        onSubmit={(ev) => {
          ev.preventDefault();
          // The same length, at the new time.
          move.mutate({
            id: e.id,
            start_at: start,
            end_at: start + (e.end_at - e.start_at),
            allow_conflict: anyway,
          });
        }}
      >
        <Field label={t("New time")}>
          <Input type="datetime-local" value={when} onChange={(x) => setWhen(x.target.value)} />
        </Field>
        {e.attendees.length > 0 && (
          <p className="text-fg2">
            {t("{who} will be told about the new time.", { who: e.attendees.join(", ") })}
          </p>
        )}
        {move.error?.code === "conflict" && (
          <Checkbox checked={anyway} onChange={setAnyway} label={t("Move it anyway")} />
        )}
        <div className="flex gap-2">
          <Button
            kind="primary"
            type="submit"
            busy={move.isPending}
            why={Number.isNaN(start) ? t("Choose a time") : undefined}
          >
            {t("Move")}
          </Button>
          <Button kind="ghost" onClick={onClose}>
            {t("Not now")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
