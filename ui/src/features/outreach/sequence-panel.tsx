/** One sequence: who it goes to and from, every message in full, when each goes, and what came back. */
import { useState } from "react";
import type { Sequence, SequenceStep } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Facts, List, Load, Row, StateLabel, Time, confirm, duration, full, nice, when } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { CandidateApproval, Checks, EditMessage, EmployerAttachments, Note, Words } from "./message";
import { APPROACH_PURPOSE, stoppers } from "./reading";
import { REPLY, SEQUENCE, STEP, TOPICS, nameOf } from "./words";

const over = (s: Sequence) => ["replied", "stopped", "bounced"].includes(s.state);

export default function SequencePanel({ id }: PanelProps) {
  const q = useOp("outreach.get", { id }, { topics: [...TOPICS, "connections"] });
  return (
    <Panel title={q.data ? nameOf(q.data.recipient) : t("Sequence")}>
      <Load query={q}>{(s) => <Detail s={s} />}</Load>
    </Panel>
  );
}

function Detail({ s }: { s: Sequence }) {
  const approve = useAction("outreach.approve");
  const pause = useAction("outreach.pause");
  const resume = useAction("outreach.resume");
  const stop = useAction("outreach.stop");
  const left = s.steps.filter((x) => x.state === "draft");
  const employer = s.purpose === APPROACH_PURPOSE;
  const bad = left.some((x) => stoppers(x.checks).length > 0);
  return (
    <div className="flex flex-col gap-6">
      <div>
        <StateLabel state={s.state} words={SEQUENCE} />
        <p className="mt-1 text-fg2 text-pretty">{s.reason ?? s.explain}</p>
      </div>
      {employer && !over(s) && left.length > 0 && !s.steps.some((x) => x.files?.length) && (
        <CandidateApproval />
      )}
      {!over(s) && (
        <div className="flex flex-wrap gap-2">
          {!employer && s.approval === "sequence" && left.length > 1 && (
            <Button
              kind="primary"
              busy={approve.isPending}
              why={bad && t("One of the messages cannot be sent as it is.")}
              onClick={() => approve.mutate({ id: s.id, fingerprint: s.fingerprint })}
            >
              {t("Approve all {n}", { n: left.length })}
            </Button>
          )}
          {s.state === "paused" ? (
            <Button busy={resume.isPending} onClick={() => resume.mutate({ id: s.id })}>
              {t("Resume")}
            </Button>
          ) : (
            s.state !== "finished" && (
              <Button busy={pause.isPending} onClick={() => pause.mutate({ id: s.id })}>
                {t("Pause")}
              </Button>
            )
          )}
          <Button
            kind="danger"
            busy={stop.isPending}
            onClick={async () => {
              const yes = await confirm({
                title: t("Stop this sequence?"),
                about: t("Nothing more is sent, and it cannot be started again."),
                action: t("Stop it"),
                danger: true,
              });
              if (yes) stop.mutate({ id: s.id });
            }}
          >
            {t("Stop")}
          </Button>
        </div>
      )}
      <Facts
        rows={[
          [t("To"), `${s.recipient.address} (${nice(s.recipient.channel)})`],
          [t("From"), s.sender ?? t("An account that is not connected")],
          [t("For"), nice(s.purpose)],
          [t("About"), s.about && <Subject kind={s.about.type} id={s.about.id} />],
          [t("Next"), s.next_at && full(s.next_at)],
          [t("Time zone"), s.timezone],
          [
            t("Conversation"),
            s.thread_id && (
              <Link to={`/inbox?t=${s.thread_id}`} className="underline underline-offset-2">
                {t("Read it in the inbox")}
              </Link>
            ),
          ],
        ]}
      />
      <ol className="flex flex-col gap-6" aria-label={t("Messages")}>
        {s.steps.map((x, i) => (
          <li key={x.id}>
            <Step s={s} x={x} first={i === 0} />
          </li>
        ))}
      </ol>
      <Answers id={s.id} />
    </div>
  );
}

function Subject({ kind, id }: { kind: string; id: string }) {
  const o = useOp("objects.get", { id });
  const title = o.data?.title || nice(kind);
  if (kind !== "customer" && kind !== "invoice") return title;
  return (
    <button type="button" className="underline underline-offset-2" onClick={() => openPanel(kind, id)}>
      {title}
    </button>
  );
}

/** When it goes or went, as a person would say it. */
function timing(x: SequenceStep, first: boolean): string {
  if (x.sent_at) return t("Sent {when}", { when: when(x.sent_at) });
  if (x.state === "uncertain") return x.due_at ? t("We tried on {when}", { when: full(x.due_at) }) : "";
  if (["skipped", "cancelled", "sending"].includes(x.state)) return "";
  if (x.due_at) {
    const at = full(x.due_at);
    return x.state === "approved" ? t("Goes {when}", { when: at }) : t("Would go {when}", { when: at });
  }
  const timed = x as SequenceStep & {
    at?: number | null;
    after_hours?: number | null;
    timing?: string | null;
  };
  if (timed.at) {
    const said = t("At {when}, or earlier if that is in quiet hours", { when: full(timed.at) });
    return timed.timing ? `${timed.timing}. ${said}` : said;
  }
  if (timed.after_hours) {
    return t("{n} hours after the one before, or earlier if that is in quiet hours", {
      n: timed.after_hours,
    });
  }
  if (first) return "";
  if (x.working_days) return t("{n} working days after the one before", { n: x.working_days });
  return t("{time} after the one before", { time: duration((x.after_days ?? 0) * 86_400_000) });
}

function Step({ s, x, first }: { s: Sequence; x: SequenceStep; first: boolean }) {
  const [editing, setEditing] = useState(false);
  const approve = useAction("outreach.approve");
  const undo = useAction("outreach.undo");
  const skip = useAction("outreach.skip");
  const settle = useAction("outreach.settle");
  const one = { id: s.id, step: x.id };
  const open = !over(s) && (x.state === "draft" || x.state === "approved");
  return (
    <section aria-label={t("Message {n}", { n: x.n })} className="flex flex-col gap-2.5">
      <header className="flex flex-wrap items-center justify-between gap-x-3">
        <h3 className="font-semibold">{t("Message {n}", { n: x.n })}</h3>
        <StateLabel state={x.state} words={STEP} />
      </header>
      {timing(x, first) && <p className="-mt-2 text-sm text-mute">{timing(x, first)}</p>}
      {editing ? (
        <EditMessage
          id={s.id}
          step={x.id}
          subject={x.subject}
          text={x.text}
          onClose={() => setEditing(false)}
        />
      ) : (
        <Words subject={x.subject} text={x.text} />
      )}
      {s.purpose === APPROACH_PURPOSE && <EmployerAttachments step={x} />}
      {open && <Checks checks={x.checks} due={x.due_at} />}
      {x.problem && !stoppers(x.checks).length && <Note tone="needs">{x.problem}</Note>}
      {x.state === "uncertain" && (
        <>
          <p className="text-fg2 text-pretty">
            {t(
              "We lost the connection while sending, so it may have gone out. Look in the sending account, then say what you found. It is never sent again by itself.",
            )}
          </p>
          <div className="flex flex-wrap gap-2">
            <Button busy={settle.isPending} onClick={() => settle.mutate({ ...one, sent: true })}>
              {t("It was sent")}
            </Button>
            <Button busy={settle.isPending} onClick={() => settle.mutate({ ...one, sent: false })}>
              {t("It was not sent")}
            </Button>
          </div>
        </>
      )}
      {open && !editing && (
        <div className="flex flex-wrap gap-2">
          {s.purpose !== APPROACH_PURPOSE && x.state === "draft" && (
            <Button
              busy={approve.isPending}
              why={stoppers(x.checks).length > 0 && t("Change it or leave it out.")}
              onClick={() => approve.mutate({ ...one, fingerprint: x.fingerprint })}
            >
              {t("Approve")}
            </Button>
          )}
          {x.state === "approved" && (
            <Button busy={undo.isPending} onClick={() => undo.mutate(one)}>
              {t("Take back")}
            </Button>
          )}
          <Button kind="ghost" onClick={() => setEditing(true)}>
            {t("Edit")}
          </Button>
          <Button kind="ghost" busy={skip.isPending} onClick={() => skip.mutate(one)}>
            {t("Leave it out")}
          </Button>
        </div>
      )}
    </section>
  );
}

function Answers({ id }: { id: string }) {
  const q = useOp("outreach.replies", { sequence_id: id }, { topics: TOPICS });
  if (!q.data?.length) return null;
  return (
    <section>
      <h3 className="mb-1 font-semibold">{t("What came back")}</h3>
      <List>
        {q.data.map((r) => (
          <Row
            key={r.id}
            title={r.intent ? nice(r.intent) : t(REPLY[r.kind])}
            sub={r.summary ?? r.why}
            meta={<Time at={r.received_at} />}
          />
        ))}
      </List>
    </section>
  );
}
