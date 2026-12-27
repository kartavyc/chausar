/**
 * The emails to one person at an employer, exactly as they would leave, and the candidate's yes to
 * them. A yes is recorded in their words, for the text on screen: if it changed, the engine refuses.
 */
import type { Candidate, Sequence } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { language, t } from "@/i18n";
import { Button, CopyButton, Empty, ErrorNote, Load, bytes, full, toast } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { Checks, EmployerAttachments, Words } from "../outreach/message";
import { APPROACH_PURPOSE, stoppers } from "../outreach/reading";
import { isOver, useCandidateRecord } from "./record";
import { useTheirWords } from "./their-words";
import { TOPICS, first } from "./words";

type EmployerApprovalQuestionInput = {
  sequence_id: string;
  step: number | null;
  fingerprint: string;
  language: "en" | "hi";
  direct: boolean;
};
type EmployerApprovalQuestion = { id: string; subject: string; text: string; code: string | null };

declare module "@/contracts" {
  interface Ops {
    "careers.approach_question": { input: EmployerApprovalQuestionInput; output: EmployerApprovalQuestion };
  }
}

/** `id` is the candidate's id and the sequence's, with a slash between. */
export default function ApproachPanel({ id }: PanelProps) {
  const [candidate = "", sequence = ""] = id.split("/");
  const person = useOp("careers.candidate", { id: candidate }, { topics: TOPICS });
  const seq = useOp("outreach.get", { id: sequence }, { topics: [...TOPICS, "connections"] });
  return (
    <Panel title={t("Email to an employer")}>
      <Load query={person}>
        {(p) => (
          <Load query={seq}>{(s) => <Body key={`${p.candidate.id}:${s.id}`} c={p.candidate} s={s} />}</Load>
        )}
      </Load>
    </Panel>
  );
}

function Body({ c, s }: { c: Candidate; s: Sequence }) {
  const record = useCandidateRecord(c.ref);
  const theirs =
    s.purpose === APPROACH_PURPOSE &&
    s.about?.type === "candidate" &&
    (s.about.id === c.id || s.about.id === record.id);
  if (!theirs) {
    if (record.pending) return null;
    if (record.error) return <ErrorNote error={record.error} onRetry={record.retry} />;
    return <Empty title={t("This is not one of their emails to an employer")} />;
  }
  const over = isOver(s.state);
  const drafts = over ? [] : s.steps.filter((x) => x.state === "draft");
  // One yes covers all the drafts only where they chose that. Otherwise it is for the next one alone.
  const asked = s.approval === "sequence" ? drafts : drafts.slice(0, 1);
  // The whole fingerprint covers edits and timing. The next draft can also change
  // without it changing, for example when another client approves the first email.
  const version = [
    s.fingerprint,
    s.updated_at,
    s.approval,
    ...drafts.flatMap((x) => [x.id, x.fingerprint]),
  ].join(":");
  const attached = asked.some((x) => x.files?.length);
  return (
    <div className="flex flex-col gap-5">
      <p className="text-fg2 text-pretty">{s.reason ?? s.explain}</p>
      <p className="text-sm text-mute wrap-anywhere">
        {t("To {to}", {
          to: s.recipient.name ? `${s.recipient.name} <${s.recipient.address}>` : s.recipient.address,
        })}
        {" · "}
        {t("From {from}", { from: s.sender ?? t("an account that is not connected") })}
      </p>
      {s.steps.map((x) => (
        <section key={x.id} aria-label={t("Email {n}", { n: x.n })} className="flex flex-col gap-2">
          <h3 className="font-semibold">{t("Email {n}", { n: x.n })}</h3>
          {x.state === "draft" && x.due_at != null && !over && (
            <p className="text-sm text-mute">{t("Would go {when}", { when: full(x.due_at) })}</p>
          )}
          <Words subject={x.subject} text={x.text} />
          {asked.includes(x) ? (
            <EmployerAttachments step={x} />
          ) : (
            !!x.files?.length && (
              <ul className="text-sm wrap-anywhere" aria-label={t("Attachments for email {n}", { n: x.n })}>
                {x.files.map((f) => (
                  <li key={f.id}>
                    {f.name} · {bytes(f.size)} · {f.path}
                  </li>
                ))}
              </ul>
            )
          )}
          {x.state === "draft" && !over && <Checks checks={x.checks} due={x.due_at} />}
        </section>
      ))}
      {asked.length > 0 ? (
        !attached && <TheirYes key={version} c={c} s={s} asked={asked} />
      ) : (
        <p className="text-fg2">{t("Nothing here waits for their yes.")}</p>
      )}
    </div>
  );
}

function TheirYes({ c, s, asked }: { c: Candidate; s: Sequence; asked: Sequence["steps"] }) {
  const owner = useOwner();
  const can = useCan();
  const words = useTheirWords(c.id);
  const ask = useAction("careers.approach_question", { quiet: true, onSuccess: words.reset });
  const yes = useAction("careers.approach_approve", {
    quiet: true,
    onSuccess: () => {
      words.reset();
      toast({ title: t("Their yes is recorded"), tone: "done" });
    },
  });
  if (
    !owner ||
    !can("careers.approach_question") ||
    !can("careers.approach_approve") ||
    !can("careers.statement_add") ||
    !can("outreach.approve")
  )
    return (
      owner !== undefined && (
        <p className="text-sm text-mute">{t("Only the owner can record a yes for someone.")}</p>
      )
    );
  const all = asked.length > 1;
  const next = asked[0]!;
  const selection = {
    sequence_id: s.id,
    step: s.approval === "sequence" ? null : next.n,
    fingerprint: s.approval === "sequence" ? s.fingerprint : next.fingerprint,
  };
  const question = ask.data;
  const reply = words.words.toLowerCase().replace(/[.!।]$/, "");
  const clear =
    !!question?.code && ["yes", "haan", "हाँ"].some((answer) => reply === `${answer} ${question.code}`);
  const error = ask.error ?? words.error ?? yes.error;
  const run = async () => {
    if (!question || !clear) return;
    const said = await words.keep();
    const recorded = { ...selection, ...said, question_id: question.id };
    yes.mutate(recorded);
  };
  return (
    <section className="flex flex-col gap-3 border-t border-line pt-5">
      <h3 className="font-semibold">{t("{name} said yes to you directly?", { name: first(c.name) })}</h3>
      <p className="text-sm text-fg2 text-pretty">
        {all
          ? t(
              "Record it only for the emails above that are still waiting. Read each one first. They then go at their times.",
            )
          : t("Record it only for email {n}, which you have read. It then goes at its time.", { n: next.n })}
      </p>
      {question ? (
        <section className="flex flex-col gap-2" aria-label={t("Approval question")}>
          <p className="text-sm text-fg2">
            {t("Show this exact question to the candidate. Record their whole reply with the code.")}
          </p>
          <Words subject={question.subject} text={question.text} />
          <div className="flex items-center gap-2">
            <code aria-label={t("Reply code")}>{question.code}</code>
            <CopyButton text={`${question.subject}\n\n${question.text}`} />
          </div>
        </section>
      ) : null}
      <div>
        <Button
          busy={ask.isPending}
          onClick={() =>
            ask.mutate({
              ...selection,
              language: language() === "hi" ? "hi" : "en",
              direct: true,
            })
          }
        >
          {question ? t("Refresh approval question") : t("Show approval question")}
        </Button>
      </div>
      {words.fields}
      {error && <ErrorNote error={error} />}
      <div>
        <Button
          kind="primary"
          busy={words.busy || yes.isPending}
          why={
            asked.some((x) => stoppers(x.checks).length > 0)
              ? t("One of the messages cannot be sent as it is.")
              : !clear && t("Record their full yes with the reply code.")
          }
          onClick={() => void run().catch(() => {})}
        >
          {t("Record their yes")}
        </Button>
      </div>
    </section>
  );
}
