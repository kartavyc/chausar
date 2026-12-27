/**
 * A person's interviews, and the two things that start one: the times they can do, and the times an
 * employer offered. Times are never guessed: each comes from the person or the employer.
 */
import { useState } from "react";
import type { Proposed, InterviewSlot } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { locale, t, tn } from "@/i18n";
import {
  Button,
  Field,
  ErrorNote,
  Input,
  List,
  Load,
  Row,
  Section,
  Select,
  StateLabel,
  Status,
  toast,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { useTheirWords } from "./their-words";
import { INTERVIEW, TOPICS } from "./words";

const none = <p className="py-1 text-mute">{t("None yet")}</p>;
const LENGTHS = [30, 45, 60, 90] as const;

/** A moment in words, on this device's clock. */
export function at(ms: number): string {
  return new Date(ms).toLocaleString(locale(), {
    weekday: "short",
    day: "numeric",
    month: "short",
    hour: "numeric",
    minute: "2-digit",
  });
}

/** Times typed as start and length, one per line of the form. */
export function SlotFields({
  slots,
  onChange,
}: {
  slots: InterviewSlot[];
  onChange: (s: InterviewSlot[]) => void;
}) {
  const [start, setStart] = useState("");
  const [minutes, setMinutes] = useState<string>("60");
  const add = () => {
    const s = Date.parse(start);
    if (Number.isNaN(s)) return;
    onChange([...slots, { starts_at: s, ends_at: s + Number(minutes) * 60_000 }]);
    setStart("");
  };
  return (
    <div className="flex flex-col gap-2">
      {slots.length > 0 && (
        <ul className="flex flex-col gap-1">
          {slots.map((s, i) => (
            <li key={i} className="flex items-center gap-2">
              <span className="nums">
                {at(s.starts_at)} · {tn((s.ends_at - s.starts_at) / 60_000, "1 minute", "{n} minutes")}
              </span>
              <Button size="sm" kind="ghost" onClick={() => onChange(slots.filter((_, j) => j !== i))}>
                {t("Remove")}
              </Button>
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-wrap items-end gap-2">
        <Field label={t("Starts")}>
          <Input type="datetime-local" value={start} onChange={(e) => setStart(e.target.value)} />
        </Field>
        <Field label={t("How long")}>
          <Select
            value={minutes}
            onChange={setMinutes}
            options={LENGTHS.map((n) => ({ value: String(n), label: tn(n, "1 minute", "{n} minutes") }))}
          />
        </Field>
        <Button why={!start && t("Choose a start first")} onClick={add}>
          {t("Add this time")}
        </Button>
      </div>
    </div>
  );
}

export function Interviews({ id }: { id: string }) {
  const can = useCan();
  const q = useOp("careers.interviews", { candidate_id: id }, { topics: TOPICS });
  const [form, setForm] = useState<"none" | "offered" | "free">("none");
  return (
    <Section
      title={t("Interviews")}
      aside={
        form === "none" && (
          <div className="flex gap-1.5">
            {can("careers.availability_set") && can("careers.statement_add") && (
              <Button size="sm" kind="ghost" onClick={() => setForm("free")}>
                {t("Times they can do")}
              </Button>
            )}
            {can("careers.interview_propose") && (
              <Button size="sm" onClick={() => setForm("offered")}>
                {t("Times an employer offered")}
              </Button>
            )}
          </div>
        )
      }
    >
      {form === "offered" && (
        <Offered
          candidate={id}
          onClose={() => setForm("none")}
          // A new interview announces no change, so the list is read again here.
          onMade={() => void q.refetch()}
        />
      )}
      {form === "free" && <Free candidate={id} onClose={() => setForm("none")} />}
      <Load query={q} empty={none}>
        {(list) => (
          <List>
            {list.map((i) => (
              <Row
                stack
                key={i.id}
                title={`${i.company}, ${i.title}${i.round > 1 ? ` · ${t("round {n}", { n: i.round })}` : ""}`}
                sub={
                  i.starts_at
                    ? `${at(i.starts_at)}${i.place ? ` · ${i.place}` : ""}`
                    : tn(i.slots.length, "1 time offered", "{n} times offered")
                }
                meta={
                  <>
                    {i.calendar_error && <span className="text-sm">{t("Check calendar")}</span>}
                    {i.calendar_review ? (
                      <Status tone="needs" className="whitespace-normal">
                        {t("Not counted until checked")}
                      </Status>
                    ) : (
                      <StateLabel state={i.state} words={INTERVIEW} />
                    )}
                  </>
                }
                onOpen={() => openPanel("job-interview", `${id}~${i.id}`)}
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

/** The employer offered times: matched with what the person said they can do. */
function Offered({
  candidate,
  onClose,
  onMade,
}: {
  candidate: string;
  onClose: () => void;
  onMade: () => void;
}) {
  const apps = useOp("careers.applications", { candidate_id: candidate }, { topics: TOPICS });
  const open = (apps.data ?? []).filter((a) => ["handed_over", "reported", "submitted"].includes(a.state));
  const [job, setJob] = useState("");
  const [round, setRound] = useState("1");
  const [slots, setSlots] = useState<InterviewSlot[]>([]);
  const [result, setResult] = useState<Proposed | null>(null);
  const propose = useAction("careers.interview_propose", {
    quiet: true,
    onSuccess: (out) => {
      setResult(out);
      onMade();
    },
  });
  const chosen = job || open[0]?.opportunity_id || "";
  if (result)
    return (
      <div className="mb-4 flex flex-col gap-2 rounded-md border border-line px-3 py-2.5">
        <p>
          {result.asked
            ? t("None of these fit the times they gave, so they are asked which they can do.")
            : tn(
                result.can_do.length,
                "1 of these fits the times they gave.",
                "{n} of these fit the times they gave.",
              )}
        </p>
        <ul className="flex flex-col gap-0.5 text-sm text-fg2">
          {result.can_do.map((s) => (
            <li key={s.starts_at}>{at(s.starts_at)}</li>
          ))}
        </ul>
        <div>
          <Button size="sm" onClick={onClose}>
            {t("Done")}
          </Button>
        </div>
      </div>
    );
  return (
    <form
      className="mb-6 flex max-w-xl flex-col gap-3"
      aria-label={t("Times an employer offered")}
      onSubmit={(e) => {
        e.preventDefault();
        if (chosen && slots.length)
          propose.mutate({ opportunity_id: chosen, slots, round: Number(round) || 1 });
      }}
    >
      {open.length === 0 ? (
        <p className="text-fg2">{t("They have not applied anywhere yet, so no employer can offer times.")}</p>
      ) : (
        <>
          <Field label={t("Which job")}>
            <Select
              value={chosen}
              onChange={setJob}
              options={open.map((a) => ({
                value: a.opportunity_id,
                label: `${a.pack.title}, ${a.pack.company}`,
              }))}
            />
          </Field>
          <Field label={t("Round")}>
            <Input
              inputMode="numeric"
              className="w-20"
              value={round}
              onChange={(e) => setRound(e.target.value)}
            />
          </Field>
          <SlotFields slots={slots} onChange={setSlots} />
        </>
      )}
      {propose.error && <ErrorNote error={propose.error} />}
      <div className="flex gap-2">
        {open.length > 0 && (
          <Button
            type="submit"
            kind="primary"
            busy={propose.isPending}
            why={!slots.length && t("Add at least one time first")}
          >
            {t("Match with their times")}
          </Button>
        )}
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}

/** The times the person said they can do, in their words. */
function Free({ candidate, onClose }: { candidate: string; onClose: () => void }) {
  const words = useTheirWords(candidate);
  const [slots, setSlots] = useState<InterviewSlot[]>([]);
  const [replace, setReplace] = useState("add");
  const save = useAction("careers.availability_set", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Their times are kept"), tone: "done" });
      onClose();
    },
  });
  const run = async () =>
    save.mutate({ candidate_id: candidate, slots, replace: replace === "replace", ...(await words.keep()) });
  return (
    <form
      className="mb-6 flex max-w-xl flex-col gap-3"
      aria-label={t("Times they can do")}
      onSubmit={(e) => {
        e.preventDefault();
        if (slots.length && words.ready) void run();
      }}
    >
      <SlotFields slots={slots} onChange={setSlots} />
      <Field label={t("Their earlier times")}>
        <Select
          value={replace}
          onChange={setReplace}
          options={[
            { value: "add", label: t("Keep them too") },
            { value: "replace", label: t("Forget them") },
          ]}
        />
      </Field>
      {words.fields}
      {words.error && <ErrorNote error={words.error} />}
      {save.error && <ErrorNote error={save.error} />}
      <div className="flex gap-2">
        <Button
          type="submit"
          kind="primary"
          busy={words.busy || save.isPending}
          why={
            !slots.length ? t("Add at least one time first") : !words.ready && t("Write what they said first")
          }
        >
          {t("Keep their times")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}
