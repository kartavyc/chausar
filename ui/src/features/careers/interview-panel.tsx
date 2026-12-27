/**
 * One interview, from offered times to what came of it. A time is booked only with the dated message
 * that set it, the calendar waits for the person's own confirmation, and an outcome without a dated
 * reference stays their word.
 */
import { useState } from "react";
import type { HowItWent, Interview, Prep, Reference, InterviewSlot } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { bookingTime } from "@/features/calendar/booking";
import {
  Button,
  ErrorNote,
  Field,
  Input,
  Load,
  Segmented,
  Select,
  StateLabel,
  Status,
  Textarea,
  date,
  toast,
  useNow,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { CalendarStatus } from "./calendar";
import { SlotFields, at } from "./interviews";
import { useTheirWords } from "./their-words";
import { INTERVIEW, TOPICS } from "./words";

const OUTCOME: Record<HowItWent, string> = {
  offer: "They got an offer",
  next_round: "Another round",
  rejected: "Not taken",
  withdrawn: "They withdrew",
  unknown: "Not known yet",
};
const SOURCE: Record<string, string> = {
  email: "An email",
  invitation: "A calendar invitation",
  message: "A message",
};

export default function InterviewPanel({ id }: PanelProps) {
  const [candidate, interview] = id.split("~") as [string, string];
  const q = useOp("careers.interviews", { candidate_id: candidate }, { topics: TOPICS });
  const i = q.data?.find((x) => x.id === interview);
  return (
    <Panel title={i ? `${i.company}, ${i.title}` : t("Interview")}>
      <Load query={q}>
        {() => (i ? <Body i={i} /> : <p className="text-fg2">{t("This interview is not here any more.")}</p>)}
      </Load>
    </Panel>
  );
}

function Body({ i }: { i: Interview }) {
  const can = useCan();
  const [doing, setDoing] = useState<"" | "book" | "move" | "confirm" | "cancel" | "outcome">("");
  const live = i.state === "scheduled" || i.state === "confirmed";
  const close = () => setDoing("");
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-1">
        {i.calendar_review ? (
          <Status tone="needs" className="font-medium whitespace-normal">
            {t("Not counted until checked")}
          </Status>
        ) : (
          <StateLabel state={i.state} words={INTERVIEW} />
        )}
        {i.round > 1 && <p className="text-sm text-mute">{t("round {n}", { n: i.round })}</p>}
        {i.starts_at && (
          <p className="nums">
            {i.calendar_review && i.ends_at
              ? t("Original time · {time}", { time: bookingTime(i.starts_at, i.ends_at) })
              : at(i.starts_at)}
            {!i.calendar_review &&
              i.ends_at &&
              ` · ${tn((i.ends_at - i.starts_at) / 60_000, "1 minute", "{n} minutes")}`}
            {i.place && ` · ${i.place}`}
          </p>
        )}
        {i.reference && (
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Set by {what} of {day}: {id}", {
              what: t(SOURCE[i.reference.source] ?? i.reference.source).toLowerCase(),
              day: date(i.reference.dated),
              id: i.reference.id,
            })}
          </p>
        )}
        {i.confirmed_at && (
          <p className="text-sm text-fg2">{t("They confirmed on {day}", { day: date(i.confirmed_at) })}</p>
        )}
        {i.state === "scheduled" && (
          <p className="text-sm text-fg2">{t("The calendar entry waits until they confirm the time.")}</p>
        )}
        {!i.calendar_review && (
          <p className="text-sm text-mute">
            {i.counts
              ? t("Included in the interview total.")
              : i.state === "proposed"
                ? t("A dated message is needed before this interview counts.")
                : t("Excluded from the interview total.")}
          </p>
        )}
        {i.outcome && (
          <p>
            {t(OUTCOME[i.outcome as HowItWent] ?? i.outcome)}
            {!i.outcome_evidence && (
              <span className="text-sm text-mute"> · {t("their word, not counted in results")}</span>
            )}
          </p>
        )}
        {i.cancel_reason && <p className="text-fg2">{t("Called off: {why}", { why: i.cancel_reason })}</p>}
      </div>

      <CalendarStatus i={i} />
      {i.calendar_name && i.calendar_event && (doing === "move" || doing === "cancel") && (
        <p className="text-sm text-fg2">
          {i.calendar_review
            ? t(
                "Check the original calendar before making other plans. Removing an entry still needs approval.",
              )
            : doing === "move"
              ? t(
                  "The original entry stays until you approve removal. The new time needs fresh confirmation from the candidate and a separate booking approval.",
                )
              : t("The original entry stays until you approve its removal.")}
        </p>
      )}
      {i.state === "proposed" && i.slots.length > 0 && (
        <section className="flex flex-col gap-1">
          <h3 className="font-semibold">{t("Times offered that they can do")}</h3>
          <ul className="flex flex-col gap-0.5">
            {i.slots.map((s) => (
              <li key={s.starts_at} className="nums">
                {at(s.starts_at)}
              </li>
            ))}
          </ul>
        </section>
      )}

      {doing === "book" && <Book i={i} op="careers.interview_schedule" onClose={close} />}
      {doing === "move" && <Book i={i} op="careers.interview_reschedule" onClose={close} />}
      {doing === "confirm" && <Confirm i={i} onClose={close} />}
      {doing === "cancel" && <Cancel i={i} onClose={close} />}
      {doing === "outcome" && <Outcome i={i} onClose={close} />}

      {!doing && (
        <div className="flex flex-wrap gap-2">
          {i.state === "proposed" && can("careers.interview_schedule") && (
            <Button kind="primary" onClick={() => setDoing("book")}>
              {t("Book a time")}
            </Button>
          )}
          {i.state === "scheduled" && can("careers.interview_confirm") && can("careers.statement_add") && (
            <Button kind="primary" onClick={() => setDoing("confirm")}>
              {t("They confirmed the time")}
            </Button>
          )}
          {live && <Happened i={i} />}
          {i.state === "attended" && can("careers.interview_outcome") && (
            <Button kind="primary" onClick={() => setDoing("outcome")}>
              {t("Record what came of it")}
            </Button>
          )}
          {live && can("careers.interview_reschedule") && (
            <Button onClick={() => setDoing("move")}>{t("Change the time")}</Button>
          )}
          {(live || i.state === "proposed") && can("careers.interview_cancel") && (
            <Button kind="ghost" onClick={() => setDoing("cancel")}>
              {t("It was called off")}
            </Button>
          )}
        </div>
      )}

      {!i.calendar_review && (live || i.state === "attended") && <Preparation i={i} />}
    </div>
  );
}

/** A reference to the dated message that set something. */
function useReference() {
  const [source, setSource] = useState("email");
  const [id, setId] = useState("");
  const [day, setDay] = useState("");
  // A date from this device starts at local midnight. UTC midnight may still be in the future.
  const dated = Date.parse(day + "T00:00");
  const value: Reference | null = id.trim() && !Number.isNaN(dated) ? { source, id: id.trim(), dated } : null;
  return {
    value,
    fields: (
      <>
        <Field label={t("What set it")}>
          <Select
            value={source}
            onChange={setSource}
            options={Object.entries(SOURCE).map(([value, label]) => ({ value, label: t(label) }))}
          />
        </Field>
        <Field label={t("Its link, subject or id")}>
          <Input value={id} onChange={(e) => setId(e.target.value)} />
        </Field>
        <Field label={t("Written on")}>
          <Input type="date" value={day} onChange={(e) => setDay(e.target.value)} className="w-44" />
        </Field>
      </>
    ),
  };
}

function Book({
  i,
  op,
  onClose,
}: {
  i: Interview;
  op: "careers.interview_schedule" | "careers.interview_reschedule";
  onClose: () => void;
}) {
  const [slots, setSlots] = useState<InterviewSlot[]>([]);
  const [picked, setPicked] = useState(i.slots[0] ? String(i.slots[0].starts_at) : "");
  const [place, setPlace] = useState(i.place ?? "");
  const ref = useReference();
  const save = useAction(op, {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Booked"), tone: "done" });
      onClose();
    },
  });
  const offered = op === "careers.interview_schedule" && i.slots.length > 0;
  const slot = offered ? i.slots.find((s) => String(s.starts_at) === picked) : slots[0];
  return (
    <form
      className="flex flex-col gap-3"
      aria-label={op === "careers.interview_schedule" ? t("Book a time") : t("Change the time")}
      onSubmit={(e) => {
        e.preventDefault();
        if (slot && ref.value)
          save.mutate({
            id: i.id,
            starts_at: slot.starts_at,
            ends_at: slot.ends_at,
            place: place.trim() || null,
            reference: ref.value,
          });
      }}
    >
      {op === "careers.interview_reschedule" && (
        <p className="text-sm text-fg2">
          {t("The new time needs its own dated message and a fresh confirmation.")}
        </p>
      )}
      {offered ? (
        <Field label={t("Which time")}>
          <Select
            value={picked}
            onChange={setPicked}
            options={i.slots.map((s) => ({ value: String(s.starts_at), label: at(s.starts_at) }))}
          />
        </Field>
      ) : (
        <SlotFields slots={slots.slice(0, 1)} onChange={(s) => setSlots(s.slice(-1))} />
      )}
      <Field label={t("Where")} optional>
        <Input value={place} onChange={(e) => setPlace(e.target.value)} />
      </Field>
      {ref.fields}
      {save.error && <ErrorNote error={save.error} />}
      <div className="flex gap-2">
        <Button
          type="submit"
          kind="primary"
          busy={save.isPending}
          why={!slot ? t("Choose a time first") : !ref.value && t("Say which dated message set it")}
        >
          {t("Book it")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}

function Confirm({ i, onClose }: { i: Interview; onClose: () => void }) {
  const words = useTheirWords(i.candidate_id);
  const yes = useAction("careers.interview_confirm", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Confirmed"), tone: "done" });
      onClose();
    },
  });
  const run = async () => yes.mutate({ id: i.id, ...(await words.keep()) });
  return (
    <section className="flex flex-col gap-3">
      <p className="text-sm text-fg2">{t("Once they confirm, it goes into the calendar.")}</p>
      {words.fields}
      {words.error && <ErrorNote error={words.error} />}
      {yes.error && <ErrorNote error={yes.error} />}
      <div className="flex gap-2">
        <Button
          kind="primary"
          busy={words.busy || yes.isPending}
          why={!words.ready && t("Write what they said first")}
          onClick={() => void run()}
        >
          {t("Record their confirmation")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </section>
  );
}

/** Whether it took place. Both are plain facts, so one click each. */
function Happened({ i }: { i: Interview }) {
  const can = useCan();
  const went = useAction("careers.interview_attended", { quiet: true });
  const missed = useAction("careers.interview_missed", { quiet: true });
  const now = useNow();
  const started = i.starts_at != null && i.starts_at <= now;
  if (!started) return null;
  return (
    <>
      {can("careers.interview_attended") && (
        <Button kind="primary" busy={went.isPending} onClick={() => went.mutate({ id: i.id })}>
          {t("It took place")}
        </Button>
      )}
      {can("careers.interview_missed") && (
        <Button busy={missed.isPending} onClick={() => missed.mutate({ id: i.id })}>
          {t("It did not happen")}
        </Button>
      )}
      {went.error && <ErrorNote error={went.error} />}
      {missed.error && <ErrorNote error={missed.error} />}
    </>
  );
}

function Cancel({ i, onClose }: { i: Interview; onClose: () => void }) {
  const [why, setWhy] = useState("");
  const cancel = useAction("careers.interview_cancel", { quiet: true, onSuccess: onClose });
  return (
    <section className="flex flex-col gap-3">
      <Field label={t("Why")} hint={i.counts ? t("It stops counting.") : undefined}>
        <Textarea autoFocus value={why} onChange={(e) => setWhy(e.target.value)} />
      </Field>
      {cancel.error && <ErrorNote error={cancel.error} />}
      <div className="flex gap-2">
        <Button
          kind="danger"
          busy={cancel.isPending}
          why={!why.trim() && t("Say why first")}
          onClick={() => cancel.mutate({ id: i.id, why: why.trim() })}
        >
          {t("Record that it was called off")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </section>
  );
}

function Outcome({ i, onClose }: { i: Interview; onClose: () => void }) {
  const [how, setHow] = useState<HowItWent>("next_round");
  const [proof, setProof] = useState<"yes" | "no">("no");
  const ref = useReference();
  const save = useAction("careers.interview_outcome", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Kept"), tone: "done" });
      onClose();
    },
  });
  return (
    <form
      className="flex flex-col gap-3"
      aria-label={t("Record what came of it")}
      onSubmit={(e) => {
        e.preventDefault();
        save.mutate({ id: i.id, outcome: how, evidence: proof === "yes" ? ref.value : null });
      }}
    >
      <Field label={t("What came of it")}>
        <Select
          value={how}
          onChange={(v) => setHow(v as HowItWent)}
          options={(Object.keys(OUTCOME) as HowItWent[]).map((k) => ({ value: k, label: t(OUTCOME[k]) }))}
        />
      </Field>
      <Segmented
        label={t("Is there a dated message that says so")}
        value={proof}
        onChange={(v) => setProof(v as "yes" | "no")}
        options={[
          { value: "no", label: t("Only their word") },
          { value: "yes", label: t("A dated message") },
        ]}
      />
      {proof === "yes" ? (
        ref.fields
      ) : (
        <p className="text-sm text-fg2">{t("Kept as their word and left out of results.")}</p>
      )}
      {save.error && <ErrorNote error={save.error} />}
      <div className="flex gap-2">
        <Button
          type="submit"
          kind="primary"
          busy={save.isPending}
          why={proof === "yes" && !ref.value && t("Say which dated message first")}
        >
          {t("Keep it")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}

/** What to show in the interview, each line traced to the posting and to confirmed claims. */
function Preparation({ i }: { i: Interview }) {
  const can = useCan();
  const kept = useOp("careers.interview_prep_get", { id: i.id }, { topics: TOPICS });
  const [made, setMade] = useState<Prep | null>(null);
  const make = useAction("careers.interview_prep", { quiet: true, onSuccess: (p) => setMade(p) });
  const p = made ?? (kept.data as Prep | null | undefined) ?? null;
  return (
    <section className="flex flex-col gap-3 border-t border-line pt-5" aria-label={t("Preparation")}>
      <h3 className="font-semibold">{t("Preparation")}</h3>
      {p ? (
        <>
          {p.strengths.length > 0 && (
            <ul className="flex flex-col gap-2.5">
              {p.strengths.map((s, n) => (
                <li key={n}>
                  <p>{s.says}</p>
                  <p className="text-sm text-fg2">
                    {t('The posting says: "{quote}"', { quote: s.posting_quote })}
                  </p>
                </li>
              ))}
            </ul>
          )}
          {p.topics.length > 0 && (
            <div>
              <p className="text-sm text-mute">{t("Likely to come up")}</p>
              <ul className="flex list-disc flex-col gap-1 pl-5">
                {p.topics.map((x) => (
                  <li key={x}>{x}</li>
                ))}
              </ul>
            </div>
          )}
          {p.employer.length > 0 && (
            <div>
              <p className="text-sm text-mute">{t("About the employer")}</p>
              <ul className="flex flex-col gap-1">
                {p.employer.map((e) => (
                  <li key={e.url}>
                    {e.text} <span className="text-sm text-mute wrap-anywhere">{e.url}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {p.dropped > 0 && (
            <Status tone="quiet">
              {tn(
                p.dropped,
                "1 point was left out because it could not be traced",
                "{n} points were left out because they could not be traced",
              )}
            </Status>
          )}
        </>
      ) : (
        <p className="text-fg2">
          {t("Made from the posting and what they confirmed. Anything that cannot be traced is left out.")}
        </p>
      )}
      {make.error && <ErrorNote error={make.error} />}
      {can("careers.interview_prep") && (
        <div>
          <Button busy={make.isPending} onClick={() => make.mutate({ id: i.id })}>
            {p ? t("Prepare again") : t("Prepare them")}
          </Button>
        </div>
      )}
    </section>
  );
}
