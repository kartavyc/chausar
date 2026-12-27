/**
 * An email to an employer that the candidate said yes to. Only a person may let it go, and only the
 * version they said yes to: if it changed since, there is nothing to send until they are asked again.
 */
import type { SequenceStep, Todo } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Empty, ErrorNote, Load, Status, toast, when } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, closePanel } from "@/shell/panel";
import { useMay, useOwner } from "@/shell/role";
import { EmployerAttachments } from "../outreach/message";
import { TOPICS } from "./words";

type Release = { sequence_id?: string; step?: string | null; fingerprint?: string };

export default function EmailPanel({ id }: PanelProps) {
  const todos = useOp("careers.todos", {}, { topics: TOPICS });
  const todo = todos.data?.find((x) => x.id === id);
  return (
    <Panel title={t("Email to an employer")}>
      <Load query={todos}>
        {() => (todo ? <Body todo={todo} /> : <Empty title={t("This was dealt with already")} />)}
      </Load>
    </Panel>
  );
}

function Body({ todo }: { todo: Todo }) {
  const r = (todo.data ?? {}) as Release;
  const seq = useOp(
    "outreach.get",
    { id: r.sequence_id ?? "" },
    { topics: [...TOPICS, "outreach_sequences"] },
  );
  return (
    <div className="flex flex-col gap-5">
      <p className="text-fg2 text-pretty">{said(todo.detail)}</p>
      <Load query={seq}>
        {(s) => {
          const attached = s.steps.filter((x) => x.files?.length);
          if (attached.length) return attached.map((x) => <EmployerAttachments key={x.id} step={x} />);
          const step = s.steps.find((x) => x.id === r.step) ?? s.steps.find((x) => x.state === "draft");
          if (!step) return <Empty title={t("There is no email left to send in this")} />;
          return (
            <Step
              todo={todo}
              sequence={s.id}
              to={s.recipient.address ?? ""}
              step={step}
              yes={r.fingerprint ?? ""}
            />
          );
        }}
      </Load>
    </div>
  );
}

function Step({
  todo,
  sequence,
  to,
  step,
  yes,
}: {
  todo: Todo;
  sequence: string;
  to: string;
  step: SequenceStep;
  yes: string;
}) {
  const known = useOwner() !== undefined;
  const may = useMay("outreach.approve");
  const finish = useAction("careers.todo_finish", { quiet: true });
  const send = useAction("outreach.approve", {
    quiet: true,
    onSuccess: () => {
      // Outreach does not close the to-do when the email is let go, so it is closed here.
      finish.mutate({ id: todo.id, note: "Approved to send" });
      toast({ title: t("It goes at its time"), tone: "done" });
      closePanel();
    },
  });
  const same = step.fingerprint === yes;
  return (
    <>
      <section className="flex flex-col gap-1.5 rounded-md bg-inner px-3 py-2.5">
        <p className="text-sm text-mute">{t("To {to}", { to })}</p>
        {step.subject && <p className="font-semibold">{step.subject}</p>}
        <p className="whitespace-pre-wrap">{step.text}</p>
      </section>
      {step.problem && <Status tone="trouble">{said(step.problem)}</Status>}
      {!same ? (
        <Status tone="needs">{t("It changed after they said yes. Ask them again before it can go.")}</Status>
      ) : !may ? (
        known && <p className="text-sm text-mute">{t("Only the owner can let an email go.")}</p>
      ) : (
        <div className="flex flex-col gap-2">
          <p className="text-sm text-fg2">
            {step.due_at
              ? t("If you say yes, it goes from their own mailbox {when}. You can take it back until then.", {
                  when: when(step.due_at),
                })
              : t(
                  "If you say yes, it goes from their own mailbox at its time. You can take it back until then.",
                )}
          </p>
          {send.error && <ErrorNote error={send.error} />}
          <div>
            <Button
              kind="primary"
              busy={send.isPending}
              onClick={() => send.mutate({ id: sequence, step: step.id, fingerprint: step.fingerprint })}
            >
              {t("Yes, send it")}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}
