import { useState } from "react";
import type { Opportunity } from "@/contracts";
import { type Output, useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Textarea, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { TOPICS } from "./words";

const blank = { company: "", company_domain: "", title: "", city: "", url: "", posted_on: "", text: "" };
export function AddPosting() {
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState(blank);
  const add = useAction("careers.role_add", {
    quiet: true,
    onSuccess: (r) => {
      if (!r.role) return;
      toast({
        title: r.added ? t("Job added") : t("This job was already on the list"),
        tone: r.added ? "done" : "quiet",
      });
      setOpen(false);
      setForm(blank);
    },
  });
  function field(key: keyof typeof blank) {
    return {
      value: form[key],
      onChange: (e: { target: { value: string } }) => setForm({ ...form, [key]: e.target.value }),
    };
  }
  return (
    <>
      <Button
        onClick={() => {
          add.reset();
          setOpen(true);
        }}
      >
        {t("Add a job")}
      </Button>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={t("Add a job")}
        about={t("Copy the details from a dated posting. Jobs are shared across candidates.")}
        actions={
          <>
            <Button onClick={() => setOpen(false)}>{t("Cancel")}</Button>
            <Button
              type="submit"
              form="job-posting"
              kind="primary"
              busy={add.isPending}
              why={!Object.values(form).every((v) => v.trim()) && t("Complete the posting first")}
            >
              {t("Save job")}
            </Button>
          </>
        }
      >
        <form
          id="job-posting"
          className="flex flex-col gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            add.mutate(form);
          }}
        >
          <Field label={t("Employer")}>
            <Input autoFocus {...field("company")} />
          </Field>
          <Field label={t("Employer domain")} hint={t("Such as acme.in")}>
            <Input {...field("company_domain")} />
          </Field>
          <Field label={t("Job title")}>
            <Input {...field("title")} />
          </Field>
          <Field label={t("City")}>
            <Input {...field("city")} />
          </Field>
          <Field label={t("Posting link")}>
            <Input type="url" {...field("url")} />
          </Field>
          <Field label={t("Posting date")}>
            <Input type="date" {...field("posted_on")} />
          </Field>
          <Field label={t("Job description")}>
            <Textarea {...field("text")} />
          </Field>
          {add.error && <ErrorNote error={add.error} />}
          {add.data?.why && !add.data.role && <p role="alert">{said(add.data.why)}</p>}
        </form>
      </Dialog>
    </>
  );
}

export function MatchJobs({ id }: { id: string }) {
  const match = useAction("careers.match", { quiet: true });
  const result = match.data;
  return (
    <div className="mb-3 flex flex-col items-start gap-2">
      <p className="text-sm text-fg2">
        {t(
          "The AI service compares open jobs with their confirmed experience. Review the shortlist before recording their decisions.",
        )}
      </p>
      <Button size="sm" busy={match.isPending} onClick={() => match.mutate({ candidate_id: id })}>
        {t("Match open jobs")}
      </Button>
      {match.error && <ErrorNote error={match.error} />}
      {result && (
        <div role="status">
          <p>
            {t("Checked {total} · New {found} · Graded {graded} · Waiting {waiting}", {
              total: result.looked_at,
              found: result.found,
              graded: result.graded,
              waiting: result.waiting,
            })}
          </p>
          {result.problems.map((p, i) => (
            <p key={i}>{said(p)}</p>
          ))}
        </div>
      )}
    </div>
  );
}

// No model writes the CV here. Every chosen line keeps the confirmed evidence behind it.
export function Prepare({ o, claims }: { o: Opportunity; claims: Output<"careers.evidence"> }) {
  const can = useCan();
  const [selected, setSelected] = useState<string[]>([]);
  const draft = useAction("careers.document_draft", { quiet: true });
  const file = useAction("careers.document_file", { quiet: true });
  const prepare = useAction("careers.application_prepare", {
    quiet: true,
    onSuccess: (a) => openPanel("job-application", a.id),
  });
  const person = useOp("careers.candidate", { id: o.candidate_id }, { topics: TOPICS });
  const applications = useOp("careers.applications", { candidate_id: o.candidate_id }, { topics: TOPICS });
  const existing = applications.data?.find(
    (a) => a.opportunity_id === o.id && a.state !== "withdrawn" && a.state !== "closed",
  );
  if (existing)
    return (
      <Button onClick={() => openPanel("job-application", existing.id)}>{t("Review application")}</Button>
    );
  const c = person.data?.candidate;
  if (
    !applications.data ||
    !c?.employers.known ||
    !can("careers.document_draft") ||
    !can("careers.document_file") ||
    !can("careers.application_prepare") ||
    !c?.consent_at ||
    c.opted_out_at ||
    c.clock !== "running" ||
    c.stage === "closed"
  )
    return null;
  const confirmed = claims.filter((e) => e.state === "confirmed");
  const lines = confirmed
    .filter((e) => selected.includes(e.id))
    .map((e) => ({ kind: "claim" as const, text: e.text, evidence_ids: [e.id] }));
  const busy = draft.isPending || file.isPending || prepare.isPending;
  const error = draft.error ?? file.error ?? prepare.error;
  async function build() {
    const doc =
      draft.data ??
      (await draft
        .mutateAsync({ candidate_id: o.candidate_id, opportunity_id: o.id, kind: "cv", lines })
        .catch(() => null));
    if (!doc || doc.problems.length) return;
    const made = file.data ?? (await file.mutateAsync({ id: doc.id }).catch(() => null));
    if (made) prepare.mutate({ opportunity_id: o.id, cv_id: made.id });
  }
  return (
    <section
      className="flex flex-col gap-3 border-t border-line pt-5"
      aria-label={t("Prepare an application")}
    >
      <h3 className="font-semibold">{t("Prepare an application")}</h3>
      <p className="text-sm text-fg2">
        {t(
          "Choose confirmed lines for this CV. It includes their name and contact details. The candidate may get a review notice. Nothing goes to the employer.",
        )}
      </p>
      {confirmed.map((e) => (
        <Checkbox
          key={e.id}
          label={e.text}
          checked={selected.includes(e.id)}
          disabled={busy}
          onChange={(yes) => {
            draft.reset();
            file.reset();
            prepare.reset();
            setSelected(yes ? [...selected, e.id] : selected.filter((id) => id !== e.id));
          }}
        />
      ))}
      {draft.data?.problems.map((p) => (
        <p role="alert" key={p.line}>
          {said(p.why)}
        </p>
      ))}
      {error && <ErrorNote error={error} />}
      <Button
        busy={busy}
        why={
          !lines.length
            ? t("Choose a confirmed line first")
            : !!draft.data?.problems.length && t("Change the selection first")
        }
        onClick={() => void build()}
      >
        {t("Prepare CV for review")}
      </Button>
    </section>
  );
}
