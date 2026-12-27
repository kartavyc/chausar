/**
 * Emails to employers for one person, as outreach keeps them, and the way to start new ones.
 * Older ones are filed under the candidate's id and newer ones under their record, so both are read.
 */
import { useState } from "react";
import type { AboutRecord, Candidate } from "@/contracts";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, List, Row, Section, StateLabel, Waiting, date, nice } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { APPROACH_PURPOSE } from "../outreach/reading";
import { ApproachDialog } from "./approach-dialog";
import { isOver, useCandidateRecord } from "./record";
import { TOPICS } from "./words";

export function Emails({ c }: { c: Candidate }) {
  const can = useCan();
  const [writing, setWriting] = useState(false);
  const record = useCandidateRecord(c.ref);
  const own = useOp("outreach.about", { type: "candidate", id: c.id }, { topics: TOPICS });
  const filed = useOp(
    "outreach.about",
    { type: "candidate", id: record.id ?? "" },
    { topics: TOPICS, enabled: !!record.id },
  );
  const reads = record.id ? [own, filed] : [own];
  const error = record.error ?? reads.find((q) => q.error)?.error;
  const pending = record.pending || reads.some((q) => q.data === undefined && !q.error);
  const found = reads.flatMap((q) => q.data ?? []);
  return (
    <Section
      title={t("Emails")}
      aside={
        c.stage !== "closed" &&
        can("careers.approach_start") && (
          <Button kind="ghost" size="sm" why={notYet(c)} onClick={() => setWriting(true)}>
            {t("Write to an employer")}
          </Button>
        )
      }
    >
      {writing && <ApproachDialog c={c} record={record.id} onClose={() => setWriting(false)} />}
      {error && (
        <ErrorNote
          className="my-2"
          error={error}
          onRetry={() => {
            record.retry();
            reads.forEach((q) => void q.refetch());
          }}
        />
      )}
      {pending ? <Waiting /> : <Sent c={c} found={found} complete={!error} />}
    </Section>
  );
}

/** Why nothing can be written for them yet. The engine checks all of this again. */
function notYet(c: Candidate): string | false {
  if (c.opted_out_at) return t("They asked us to stop.");
  if (!c.consent_at) return t("They have not agreed yet.");
  if (c.clock === "paused") return t("They are paused.");
  if (!c.employers.known) return t("We do not know where they work yet.");
  return false;
}

/** `complete` is false when something could not be read, so "none" would not be true. */
function Sent({ c, found, complete }: { c: Candidate; found: AboutRecord[]; complete: boolean }) {
  const can = useCan();
  const sequences = found.flatMap((r) => r.sequences);
  if (!sequences.length) return complete ? <p className="py-1 text-mute">{t("None yet")}</p> : null;
  const sum = (of: "sent" | "waiting" | "replied") => found.reduce((n, r) => n + r[of], 0);
  const [sent, waiting, replied] = [sum("sent"), sum("waiting"), sum("replied")];
  return (
    <>
      <p className="pb-2 text-sm text-fg2 nums">
        {[
          tn(sent, "1 sent", "{n} sent"),
          waiting > 0 && tn(waiting, "1 not gone yet", "{n} not gone yet"),
          replied > 0 && tn(replied, "1 answered", "{n} answered"),
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      <List>
        {sequences.map((s) => (
          <Row
            stack
            key={s.id}
            title={nice(s.purpose)}
            sub={s.last_sent_at ? t("Last sent {day}", { day: date(s.last_sent_at) }) : t("Not sent yet")}
            meta={<StateLabel state={s.state} />}
            actions={
              s.purpose === APPROACH_PURPOSE &&
              !isOver(s.state) &&
              can("careers.approach_approve") && (
                <Button size="sm" onClick={() => openPanel("job-approach", `${c.id}/${s.id}`)}>
                  {t("Their yes")}
                </Button>
              )
            }
            showActions
            onOpen={() => openPanel("sequence", s.id)}
          />
        ))}
      </List>
    </>
  );
}
