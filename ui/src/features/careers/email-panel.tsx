/**
 * An email to an employer that the candidate said yes to. Only a person may let it go, and only the
 * version they said yes to: if it changed since, there is nothing to send until they are asked again.
 */
import type { OutreachApprove, Sequence, SequenceStep, Todo } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Empty, ErrorNote, Load, toast, when } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, closePanel, openPanel } from "@/shell/panel";
import { useMay, useOwner } from "@/shell/role";
import { EmployerAttachments, Note, Words } from "../outreach/message";
import { APPROACH_PURPOSE } from "../outreach/reading";
import { isOver } from "./record";
import { TOPICS } from "./words";

type Release = { sequence_id: string; step: number | null; fingerprint: string };

function readRelease(data: unknown): Release | null {
  if (!data || typeof data !== "object") return null;
  const { sequence_id, step, fingerprint } = data as Record<string, unknown>;
  if (typeof sequence_id !== "string" || !sequence_id.trim()) return null;
  if (typeof fingerprint !== "string" || !fingerprint.trim()) return null;
  // Careers explicitly stores null to select the whole sequence and a number for one email.
  if (step !== null && (typeof step !== "number" || !Number.isSafeInteger(step) || step <= 0)) return null;
  return { sequence_id, step, fingerprint };
}

export default function EmailPanel({ id }: PanelProps) {
  const todos = useOp("careers.todos", {}, { topics: TOPICS });
  const todo = todos.data?.find((x) => x.id === id && x.kind === "release_email" && x.state === "open");
  return (
    <Panel title={t("Email to an employer")}>
      <Load query={todos}>
        {() => {
          if (!todo) return <Empty title={t("This was dealt with already")} />;
          const release = readRelease(todo.data);
          return release ? <Body todo={todo} release={release} /> : <Changed />;
        }}
      </Load>
    </Panel>
  );
}

function Changed() {
  return <Note tone="needs">{t("It changed after they said yes. Ask them again before it can go.")}</Note>;
}

function Body({ todo, release }: { todo: Todo; release: Release }) {
  const seq = useOp("outreach.get", { id: release.sequence_id }, { topics: [...TOPICS, "connections"] });
  return (
    <div className="flex flex-col gap-5">
      <p className="text-fg2 text-pretty">{said(todo.detail)}</p>
      <Load query={seq}>
        {(s) => {
          if (s.id !== release.sequence_id || s.purpose !== APPROACH_PURPOSE || s.about?.type !== "candidate")
            return <Changed />;
          const whole = release.step === null;
          if (whole && s.approval !== "sequence") return <Changed />;
          const drafts = isOver(s.state) ? [] : s.steps.filter((x) => x.state === "draft");
          const chosen = whole ? drafts : drafts.filter((x) => x.n === release.step);
          if (!drafts.length) return <Empty title={t("There is no email left to send in this")} />;
          if (!whole && chosen.length !== 1) return <Changed />;
          const fingerprint = whole ? s.fingerprint : chosen[0]!.fingerprint;
          const approval =
            fingerprint === release.fingerprint
              ? { id: s.id, step: whole ? null : chosen[0]!.id, fingerprint }
              : null;
          return <Drafts todo={todo} sequence={s} chosen={chosen} approval={approval} />;
        }}
      </Load>
    </div>
  );
}

function Drafts({
  todo,
  sequence,
  chosen,
  approval,
}: {
  todo: Todo;
  sequence: Sequence;
  chosen: SequenceStep[];
  approval: OutreachApprove | null;
}) {
  const owner = useOwner();
  const may = useMay("outreach.approve");
  const finish = useAction("careers.todo_finish", { quiet: true });
  const send = useAction("outreach.approve", {
    quiet: true,
    onSuccess: () => {
      finish.mutate({ id: todo.id, note: "Approved to send" });
      toast({
        title: chosen.length > 1 ? t("They go at their times") : t("It goes at its time"),
        tone: "done",
      });
      closePanel();
    },
  });
  const many = chosen.length > 1;
  const due = chosen[0]?.due_at;
  const attached = chosen.some((x) => x.files?.length);
  const missing = chosen.flatMap((x) => x.checks?.blocks ?? []).find((b) => b.code === "yes_missing");
  return (
    <>
      <p className="text-sm text-mute wrap-anywhere">
        {t("To {to}", { to: sequence.recipient.address })}
        {" · "}
        {t("From {from}", { from: sequence.sender ?? t("an account that is not connected") })}
      </p>
      {chosen.map((step) => (
        <section key={step.id} aria-label={t("Email {n}", { n: step.n })} className="flex flex-col gap-2">
          <h3 className="font-semibold">{t("Email {n}", { n: step.n })}</h3>
          {many && step.due_at != null && (
            <p className="text-sm text-mute">{t("Would go {when}", { when: when(step.due_at) })}</p>
          )}
          <Words subject={step.subject} text={step.text} />
          <EmployerAttachments step={step} />
          {step.problem && <Note tone="trouble">{said(step.problem)}</Note>}
        </section>
      ))}
      {!approval ? (
        <Changed />
      ) : missing && !attached ? (
        <div className="flex flex-col items-start gap-2">
          <Note tone="needs">{said(missing.message)}</Note>
          {owner && todo.candidate_id && (
            <Button onClick={() => openPanel("job-approach", `${todo.candidate_id}/${sequence.id}`)}>
              {t("Get approval directly")}
            </Button>
          )}
        </div>
      ) : attached ? null : !may ? (
        owner !== undefined && <p className="text-sm text-mute">{t("Only the owner can let an email go.")}</p>
      ) : (
        <div className="flex flex-col gap-2">
          <p className="text-sm text-fg2">
            {many
              ? t(
                  "If you say yes, these go from their own mailbox at their scheduled times. You can take each one back until it goes.",
                )
              : due != null
                ? t(
                    "If you say yes, it goes from their own mailbox {when}. You can take it back until then.",
                    {
                      when: when(due),
                    },
                  )
                : t(
                    "If you say yes, it goes from their own mailbox at its time. You can take it back until then.",
                  )}
          </p>
          {send.error && <ErrorNote error={send.error} />}
          <div>
            <Button kind="primary" busy={send.isPending} onClick={() => send.mutate(approval)}>
              {many ? t("Yes, send these emails") : t("Yes, send it")}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}
