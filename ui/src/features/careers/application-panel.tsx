/**
 * One application exactly as it would leave: the CV, the letter, the answers and what the employer
 * asks for. What changed since the owner last read it is marked. Recording the candidate's yes sends
 * back the fingerprint of what is on screen, so a yes is never given for words nobody saw.
 */
import { useEffect, useState } from "react";
import type { Application, Candidate, Document } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Load, Select, StateLabel, Status, Textarea, date, toast } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { AfterYes } from "./after-yes";
import { type Diff, closed, diff, readBefore, remember } from "./seen";
import { APPLICATION, TOPICS, first } from "./words";

export default function ApplicationPanel({ id }: PanelProps) {
  const app = useOp("careers.application", { id }, { topics: TOPICS });
  const a = app.data;
  return (
    <Panel title={a ? `${a.pack.title}, ${a.pack.company}` : t("Application")}>
      <Load query={app}>{(a) => <Body a={a} />}</Load>
    </Panel>
  );
}

function Body({ a }: { a: Application }) {
  const person = useOp("careers.candidate", { id: a.candidate_id }, { topics: TOPICS });
  const cv = useOp(
    "careers.document",
    { id: a.pack.cv?.document_id ?? "" },
    { topics: TOPICS, enabled: !!a.pack.cv },
  );
  const letter = useOp(
    "careers.document",
    { id: a.pack.letter?.document_id ?? "" },
    { topics: TOPICS, enabled: !!a.pack.letter },
  );
  const shown = (!a.pack.cv || cv.data) && (!a.pack.letter || letter.data);
  const lines = shown ? asLines(a, cv.data, letter.data) : null;
  // What the owner read before: at an earlier opening, or in this one if it changed meanwhile.
  const prior = readBefore(a.id, a.fingerprint);
  const changes = prior && lines ? diff(prior.lines, lines) : null;
  const ok = !!lines;
  useEffect(() => {
    if (lines) remember(a.id, a.fingerprint, lines);
    // The lines follow the fingerprint; the array itself is new on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [a.id, a.fingerprint, ok]);
  useEffect(() => () => void closed(a.id), [a.id]);
  const matches =
    (!a.pack.cv || cv.data?.fingerprint === a.pack.cv.fingerprint) &&
    (!a.pack.letter || letter.data?.fingerprint === a.pack.letter.fingerprint);
  const c = person.data?.candidate;
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-1">
        <StateLabel state={a.state} words={APPLICATION} />
        <p className="text-fg2 text-pretty">{explain(a, c)}</p>
        {a.approved_at && (
          <p className="text-sm text-mute">
            {t("Approved {day}", { day: date(a.approved_at) })}
            {a.approved_how && `: ${said(a.approved_how)}`}
          </p>
        )}
      </div>
      {changes && <Changes d={changes} />}
      {a.pack.cv && (
        <Load query={cv}>
          {(d) => <Doc title={t("CV")} d={d} same={d.fingerprint === a.pack.cv?.fingerprint} />}
        </Load>
      )}
      {a.pack.letter && (
        <Load query={letter}>
          {(d) => <Doc title={t("Cover letter")} d={d} same={d.fingerprint === a.pack.letter?.fingerprint} />}
        </Load>
      )}
      {a.pack.answers.length > 0 && (
        <section className="flex flex-col gap-2">
          <h3 className="font-semibold">{t("Answers on the form")}</h3>
          <dl className="flex flex-col gap-2.5">
            {a.pack.answers.map((x) => (
              <div key={x.question}>
                <dt className="text-sm text-mute">{x.question}</dt>
                <dd className="whitespace-pre-wrap">{x.answer}</dd>
              </div>
            ))}
          </dl>
        </section>
      )}
      {a.pack.checklist.length > 0 && (
        <section className="flex flex-col gap-2">
          <h3 className="font-semibold">{t("What the employer also asks for")}</h3>
          <ul className="flex list-disc flex-col gap-1 pl-5">
            {a.pack.checklist.map((x) => (
              <li key={x}>{x}</li>
            ))}
          </ul>
        </section>
      )}
      {a.pack.link && (
        <p className="text-sm text-mute wrap-anywhere">{t("Where it goes: {link}", { link: a.pack.link })}</p>
      )}
      {a.state === "ready" && c && <RecordYes a={a} c={c} ready={!!shown && matches} />}
      {c && <AfterYes a={a} c={c} ready={!!shown && matches} />}
    </div>
  );
}

/** Every line that will leave, in order, to compare with the last reading. */
function asLines(a: Application, cv?: Document, letter?: Document): string[] {
  return [
    ...(cv?.lines.map((l) => l.text) ?? []),
    ...(letter?.lines.map((l) => l.text) ?? []),
    ...a.pack.answers.map((x) => `${x.question}: ${x.answer}`),
    ...a.pack.checklist,
  ];
}

function explain(a: Application, c?: Candidate): string {
  const name = c ? first(c.name) : t("they");
  if (a.state === "ready")
    return a.route === "direct" || a.route === "bridge"
      ? t("After {name} approves this version, the owner can send it to {company}.", {
          name,
          company: a.pack.company,
        })
      : t(
          "Waiting for {name} to say yes. Once they do, it is handed to them to send to {company} themselves.",
          {
            name,
            company: a.pack.company,
          },
        );
  if (a.state === "handed_over") return t("{name} has it and sends it to the employer themselves.", { name });
  if (a.state === "reported")
    return t("{name} says they applied. It is their word until the employer replies.", { name });
  if (a.state === "approved")
    return t("{name} said yes to this exact version. It has not gone anywhere yet.", { name });
  if (a.state === "uncertain" && a.route === "bridge")
    return t("The employer has not confirmed this application.");
  if (a.state === "uncertain")
    return t(
      "We cannot tell whether it reached the employer. Check on their site before anything else is done.",
    );
  return "";
}

function Changes({ d }: { d: Diff }) {
  const moved = d.filter((x) => x.kind !== "same");
  return (
    <section
      className="flex flex-col gap-1.5 rounded-md border border-line px-3 py-2.5"
      aria-label={t("Changed since you last read it")}
    >
      <Status tone="needs">{t("Changed since you last read it")}</Status>
      <ul className="flex flex-col gap-1 text-sm">
        {moved.map((x, i) => (
          <li key={i} className={x.kind === "removed" ? "text-mute line-through" : ""}>
            <span className="sr-only">{x.kind === "removed" ? t("Taken out:") : t("Added:")} </span>
            {x.kind === "removed" ? "− " : "+ "}
            {x.text}
          </li>
        ))}
      </ul>
    </section>
  );
}

function Doc({ title, d, same }: { title: string; d: Document; same: boolean }) {
  return (
    <section className="flex flex-col gap-2">
      <h3 className="font-semibold">
        {title} <span className="font-normal text-mute">{t("version {n}", { n: d.version })}</span>
      </h3>
      {!same && <Status tone="trouble">{t("This is not the version in the application.")}</Status>}
      <div className="flex flex-col gap-1.5 rounded-md bg-inner px-3 py-2.5">
        {d.lines.map((l, i) =>
          l.kind === "heading" ? (
            <p key={i} className="mt-1 font-semibold first:mt-0">
              {l.text}
            </p>
          ) : (
            <p key={i} className="whitespace-pre-wrap">
              {l.text}
            </p>
          ),
        )}
      </div>
      {d.file_id && (
        <button
          type="button"
          className="self-start text-sm text-link underline"
          onClick={() => openPanel("file", d.file_id!)}
        >
          {d.kind === "cv" ? t("Open the CV as a file") : t("Open the letter as a file")}
        </button>
      )}
      {d.problems.map((p) => (
        <p key={p.line} className="text-sm">
          <Status tone="trouble">{t("Line {n}: {why}", { n: p.line, why: said(p.why) })}</Status>
        </p>
      ))}
    </section>
  );
}

/** For when the candidate said yes to the owner directly, by phone or in a message elsewhere. */
function RecordYes({ a, c, ready }: { a: Application; c: Candidate; ready: boolean }) {
  const owner = useOwner();
  const known = owner !== undefined;
  const can = useCan();
  const [words, setWords] = useState("");
  const [how, setHow] = useState<"call" | "chat" | "email">("call");
  const note = useAction("careers.statement_add", { quiet: true });
  const yes = useAction("careers.application_approve", {
    quiet: true,
    onSuccess: () => toast({ title: t("Their yes is recorded"), tone: "done" }),
  });
  const err = note.error ?? yes.error;
  if (
    (a.route === "bridge" && !owner) ||
    !can("careers.application_approve") ||
    !can("careers.statement_add")
  )
    return known && <p className="text-sm text-mute">{t("Only the owner can record a yes for someone.")}</p>;
  const run = async () => {
    const s = await note.mutateAsync({ candidate_id: c.id, kind: how, text: words.trim() });
    // The fingerprint of what is on screen now. If it changed meanwhile, the engine refuses.
    yes.mutate({ id: a.id, fingerprint: a.fingerprint, statement_id: s.id, quote: words.trim() });
  };
  return (
    <section className="flex flex-col gap-3 border-t border-line pt-5">
      <h3 className="font-semibold">{t("{name} said yes to you directly?", { name: first(c.name) })}</h3>
      <p className="text-sm text-fg2">
        {t(
          "Record it only for this version, which you have just read. If anything in it changes, they are asked again.",
        )}
      </p>
      {a.route === "bridge" && (
        <p className="text-sm text-fg2">
          {t(
            "Ask if you may send this exact application. Record their full “Yes” or ask them to approve it on their page.",
          )}
        </p>
      )}
      <Field label={t("How they said it")}>
        <Select
          value={how}
          onChange={(v) => setHow(v as typeof how)}
          options={[
            { value: "call", label: t("On a call") },
            { value: "chat", label: t("In a chat") },
            { value: "email", label: t("In an email") },
          ]}
        />
      </Field>
      <Field label={t("Their words")}>
        <Textarea value={words} onChange={(e) => setWords(e.target.value)} />
      </Field>
      {err && <ErrorNote error={err} />}
      <div>
        <Button
          kind="primary"
          busy={note.isPending || yes.isPending}
          why={!ready ? t("Wait until all of it is shown") : !words.trim() && t("Write what they said first")}
          onClick={() => void run()}
        >
          {t("Record their yes")}
        </Button>
      </div>
    </section>
  );
}
