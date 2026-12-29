/** Only the engine can offer a submission route. The owner must still send the reviewed pack. */
import { useState } from "react";
import type { Application, Candidate } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Segmented, Textarea, toast } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { useTheirWords } from "./their-words";
import { first } from "./words";

export function AfterYes({ a, c, ready }: { a: Application; c: Candidate; ready: boolean }) {
  const can = useCan();
  const owner = useOwner();
  const send = a.route === "bridge" ? owner : a.route === "direct";
  return (
    <div className="flex flex-col gap-6 border-t border-line pt-5">
      {a.state === "approved" && send && ready && can("careers.application_submit") && <Send a={a} c={c} />}
      {a.state === "handed_over" &&
        (ready || a.vacancy_problem) &&
        can("careers.application_report") &&
        can("careers.statement_add") && <Applied a={a} c={c} />}
      {a.state === "uncertain" &&
        can("careers.application_settle") &&
        (a.route === "bridge" ? owner && <Check a={a} /> : <Settle a={a} />)}
      {a.state === "submitted" && a.reference && (
        <p className="text-sm wrap-anywhere">
          {t("Employer reference: {reference}", { reference: a.reference })}
        </p>
      )}
      {["ready", "approved", "handed_over", "reported", "submitted"].includes(a.state) &&
        can("careers.application_withdraw") && <Withdraw a={a} />}
    </div>
  );
}

function Send({ a, c }: { a: Application; c: Candidate }) {
  const send = useAction("careers.application_submit", {
    quiet: true,
    onSuccess: () => toast({ title: t("Sent to the employer"), tone: "done" }),
  });
  return (
    <section className="flex flex-col gap-2">
      <h3 className="font-semibold">{t("Send it to {company}", { company: a.pack.company })}</h3>
      {a.route === "bridge" ? (
        <p className="text-sm text-fg2">
          {t("Send {name}’s files and answers once for {job}. The checklist stays here.", {
            name: c.name,
            job: a.pack.title,
          })}
        </p>
      ) : (
        <p className="text-sm text-fg2">
          {t("Exactly what is shown above goes. If it changed since their yes, it is refused.")}
        </p>
      )}
      {send.error && <ErrorNote error={send.error} />}
      <div>
        <Button
          kind="primary"
          busy={send.isPending}
          onClick={() => send.mutate({ id: a.id, fingerprint: a.fingerprint })}
        >
          {t("Send it")}
        </Button>
      </div>
    </section>
  );
}

function Applied({ a, c }: { a: Application; c: Candidate }) {
  const words = useTheirWords(c.id);
  const report = useAction("careers.application_report", {
    quiet: true,
    onSuccess: () => toast({ title: t("Kept as their word"), tone: "done" }),
  });
  const run = async () => report.mutate({ id: a.id, ...(await words.keep()) });
  return (
    <section className="flex flex-col gap-3">
      <h3 className="font-semibold">{t("{name} says they applied?", { name: first(c.name) })}</h3>
      <p className="text-sm text-fg2">
        {t("It is kept as their word, not as proof, until the employer replies.")}
      </p>
      {words.fields}
      {words.error && <ErrorNote error={words.error} />}
      {report.error && <ErrorNote error={report.error} />}
      <div>
        <Button
          busy={words.busy || report.isPending}
          why={!words.ready && t("Write what they said first")}
          onClick={() => void run()}
        >
          {t("Record that they applied")}
        </Button>
      </div>
    </section>
  );
}

function Check({ a }: { a: Application }) {
  const check = useAction("careers.application_settle", { quiet: true });
  return (
    <section className="flex flex-col items-start gap-3">
      <p className="text-sm text-fg2">
        {t("This checks the employer’s receipt without sending the application again.")}
      </p>
      {check.error && <ErrorNote error={check.error} />}
      <Button busy={check.isPending} onClick={() => check.mutate({ id: a.id, arrived: true })}>
        {t("Check application status")}
      </Button>
    </section>
  );
}

function Settle({ a }: { a: Application }) {
  const [arrived, setArrived] = useState<"yes" | "no">("yes");
  const [ref, setRef] = useState("");
  const settle = useAction("careers.application_settle", { quiet: true });
  return (
    <section className="flex flex-col gap-3">
      <h3 className="font-semibold">{t("Did it reach {company}?", { company: a.pack.company })}</h3>
      <p className="text-sm text-fg2">{t("Look on their site or in their email first.")}</p>
      <Segmented
        label={t("Did it arrive")}
        value={arrived}
        onChange={(v) => setArrived(v as "yes" | "no")}
        options={[
          { value: "yes", label: t("It arrived") },
          { value: "no", label: t("It did not") },
        ]}
      />
      {arrived === "yes" && (
        <Field label={t("Their reference")} optional>
          <Input value={ref} onChange={(e) => setRef(e.target.value)} />
        </Field>
      )}
      {settle.error && <ErrorNote error={settle.error} />}
      <div>
        <Button
          busy={settle.isPending}
          onClick={() =>
            settle.mutate({ id: a.id, arrived: arrived === "yes", reference: ref.trim() || null })
          }
        >
          {t("Settle it")}
        </Button>
      </div>
    </section>
  );
}

function Withdraw({ a }: { a: Application }) {
  const [open, setOpen] = useState(false);
  const [why, setWhy] = useState("");
  const take = useAction("careers.application_withdraw", {
    quiet: true,
    onSuccess: () => toast({ title: t("Taken back"), tone: "done" }),
  });
  if (!open)
    return (
      <div>
        <Button kind="ghost" onClick={() => setOpen(true)}>
          {t("Take it back")}
        </Button>
      </div>
    );
  return (
    <section className="flex flex-col gap-3">
      <Field label={t("Why")} hint={t("Their own words when it was their choice.")}>
        <Textarea autoFocus value={why} onChange={(e) => setWhy(e.target.value)} />
      </Field>
      {take.error && <ErrorNote error={take.error} />}
      <div className="flex gap-2">
        <Button
          kind="danger"
          busy={take.isPending}
          why={!why.trim() && t("Say why first")}
          onClick={() => take.mutate({ id: a.id, why: why.trim() })}
        >
          {t("Take it back")}
        </Button>
        <Button kind="ghost" onClick={() => setOpen(false)}>
          {t("Cancel")}
        </Button>
      </div>
    </section>
  );
}
