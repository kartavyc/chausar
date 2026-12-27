/** One message exactly as it will go out, what the rules say about it, and the form to change it. */
import { Clock } from "lucide-react";
import { useState } from "react";
import type { MessageChecks, SequenceStep } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input, Status, Textarea, bytes } from "@/kit";
import { delays, stoppers } from "./reading";

export function Words({ subject, text }: { subject?: string | null; text: string }) {
  return (
    <div className="rounded-md bg-inner px-3 py-2.5">
      {subject && <p className="mb-1 font-medium wrap-anywhere">{subject}</p>}
      <p className="whitespace-pre-wrap wrap-anywhere">{text}</p>
    </div>
  );
}

/** A status in a whole sentence. It wraps, because the end is often what to do about it. */
export function Note({ children, ...rest }: Parameters<typeof Status>[0]) {
  return (
    <Status {...rest}>
      <span className="whitespace-normal wrap-anywhere">{children}</span>
    </Status>
  );
}

export function EmployerAttachments({ step }: { step: SequenceStep }) {
  if (!step.files?.length) return null;
  return (
    <>
      <ul className="text-sm wrap-anywhere" aria-label={t("Attachments for email {n}", { n: step.n })}>
        {step.files.map((f) => (
          <li key={f.id}>
            {f.name} · {bytes(f.size)} · {f.path}
          </li>
        ))}
      </ul>
      <Note tone="trouble">
        {t(
          "Employer emails with attachments cannot be approved. Prepare the emails without files and ask the candidate again.",
        )}
      </Note>
    </>
  );
}

export function CandidateApproval() {
  return <Note tone="needs">{t("Record the candidate’s approval in Job search under Emails.")}</Note>;
}

export function Checks({ checks, due }: { checks?: MessageChecks | null; due?: number | null }) {
  const stop = stoppers(checks);
  const wait = delays(checks, due);
  const look = checks?.warnings ?? [];
  if (!stop.length && !wait.length && !look.length) return null;
  return (
    <ul className="flex flex-col gap-1" aria-label={t("What to check")}>
      {stop.map((b) => (
        <li key={b.code}>
          <Note tone="trouble">{b.message}</Note>
        </li>
      ))}
      {wait.map((b) => (
        <li key={b.code}>
          <Note tone="quiet" icon={Clock}>
            {b.message}
          </Note>
        </li>
      ))}
      {look.map((w) => (
        <li key={w.code}>
          <Note tone="needs">{w.message}</Note>
        </li>
      ))}
    </ul>
  );
}

/** Saving takes back any yes it had. `onSaved` gets the fingerprint of the words just written. */
export function EditMessage({
  id,
  step,
  subject,
  text,
  onClose,
  onSaved,
}: {
  id: string;
  step: string;
  subject?: string | null;
  text: string;
  onClose: () => void;
  onSaved?: (fingerprint: string) => void;
}) {
  const [title, setTitle] = useState(subject ?? "");
  const [body, setBody] = useState(text);
  const save = useAction("outreach.revise", {
    onSuccess: (s) => {
      const now = s.steps.find((x) => x.id === step);
      if (now) onSaved?.(now.fingerprint);
      onClose();
    },
  });
  const same = body === text && title === (subject ?? "");
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (!same && body.trim())
          save.mutate({ id, step, text: body, subject: subject === null ? undefined : title });
      }}
    >
      {subject !== null && subject !== undefined && (
        <Field label={t("Subject")}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
      )}
      <Field label={t("Message")}>
        <Textarea autoFocus rows={9} value={body} onChange={(e) => setBody(e.target.value)} />
      </Field>
      <div className="flex gap-2">
        <Button
          type="submit"
          kind="primary"
          busy={save.isPending}
          why={!body.trim() ? t("Write a message first.") : same && t("Nothing has changed.")}
        >
          {t("Save")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}
