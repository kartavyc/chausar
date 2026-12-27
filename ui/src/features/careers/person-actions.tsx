/** Pausing, carrying on, ending, starting again and erasing one person. Each says what it does first. */
import { useState } from "react";
import type { Candidate, Copy } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Field, Load, Textarea, toast } from "@/kit";
import { go } from "@/shell/router";
import { first } from "./words";

type Props = { c: Candidate; onClose: () => void };

/** A dialog with one reason field. `op` gets the person and the reason. */
function WithReason({
  title,
  about,
  label,
  button,
  danger,
  busy,
  error,
  onGo,
  onClose,
}: {
  title: string;
  about: string;
  label: string;
  button: string;
  danger?: boolean;
  busy: boolean;
  error?: { message: string; recovery?: string | null } | null;
  onGo: (why: string) => void;
  onClose: () => void;
}) {
  const [why, setWhy] = useState("");
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={title}
      about={about}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind={danger ? "danger" : "primary"}
            type="submit"
            form="careers-reason"
            busy={busy}
            why={!why.trim() && t("Say why first")}
          >
            {button}
          </Button>
        </>
      }
    >
      <form
        id="careers-reason"
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (why.trim()) onGo(why.trim());
        }}
      >
        <Field label={label}>
          <Textarea autoFocus value={why} onChange={(e) => setWhy(e.target.value)} />
        </Field>
        {error && <ErrorNote error={error} />}
      </form>
    </Dialog>
  );
}

export function Pause({ c, onClose }: Props) {
  const pause = useAction("careers.candidate_pause", { quiet: true, onSuccess: onClose });
  return (
    <WithReason
      title={t("Pause {name}?", { name: c.name })}
      about={t(
        "Reminders, deadlines and sending stop for them until they ask to carry on. Their place is kept.",
      )}
      label={t("Why")}
      button={t("Pause")}
      busy={pause.isPending}
      error={pause.error}
      onGo={(why) => pause.mutate({ id: c.id, why })}
      onClose={onClose}
    />
  );
}

/** Carrying on needs their own words, written after the pause. */
export function Resume({ c, onClose }: Props) {
  const [words, setWords] = useState("");
  const note = useAction("careers.statement_add", { quiet: true });
  const resume = useAction("careers.candidate_resume", { quiet: true, onSuccess: onClose });
  const run = async () => {
    const s = await note.mutateAsync({ candidate_id: c.id, kind: "chat", text: words.trim() });
    resume.mutate({ id: c.id, statement_id: s.id, quote: words.trim() });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Carry on with {name}?", { name: c.name })}
      about={t("Only when they asked for it. Their words are kept with this.")}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={note.isPending || resume.isPending}
            why={!words.trim() && t("Write what they said first")}
            onClick={() => void run()}
          >
            {t("Carry on")}
          </Button>
        </>
      }
    >
      <Field label={t("What {name} said", { name: first(c.name) })}>
        <Textarea autoFocus value={words} onChange={(e) => setWords(e.target.value)} />
      </Field>
      {(note.error ?? resume.error) && <ErrorNote className="mt-3" error={(note.error ?? resume.error)!} />}
    </Dialog>
  );
}

export function Close({ c, onClose }: Props) {
  const close = useAction("careers.candidate_close", { quiet: true, onSuccess: onClose });
  return (
    <WithReason
      title={t("End the service for {name}?", { name: c.name })}
      about={t(
        "Work and unsent emails stop. If they have a desk file, a final letter can come to you for review. You can start again later.",
      )}
      label={t("Why, in their words if it was their choice")}
      button={t("End the service")}
      busy={close.isPending}
      error={close.error}
      onGo={(why) => close.mutate({ id: c.id, why })}
      onClose={onClose}
    />
  );
}

export function Reopen({ c, onClose }: Props) {
  const reopen = useAction("careers.candidate_reopen", { quiet: true, onSuccess: onClose });
  return (
    <WithReason
      title={t("Start again with {name}?", { name: c.name })}
      about={t("Finding jobs starts again if their agreement still stands. Otherwise they are asked again.")}
      label={t("Why")}
      button={t("Start again")}
      busy={reopen.isPending}
      error={reopen.error}
      onGo={(why) => reopen.mutate({ id: c.id, why })}
      onClose={onClose}
    />
  );
}

/** What each kind of copy is, in words. */
const COPY: Record<string, [string, string]> = {
  candidate: ["Their record", "{n} records"],
  application: ["1 application", "{n} applications"],
  consent: ["1 consent record", "{n} consent records"],
  sequence: ["1 email sequence", "{n} email sequences"],
  document: ["1 document", "{n} documents"],
  interview: ["1 interview", "{n} interviews"],
  file: ["1 file", "{n} files"],
};
function counted(copies: Copy[]): string[] {
  const by = new Map<string, number>();
  for (const c of copies) by.set(c.type, (by.get(c.type) ?? 0) + 1);
  return [...by].map(([type, n]) => {
    const w = COPY[type];
    return w ? tn(n, w[0], w[1]) : `${type} (${n})`;
  });
}

/** Everything about them is listed before it goes, and what is kept on purpose after. */
export function Erase({ c, onClose }: Props) {
  const subject = c.phone ?? c.email ?? c.id;
  const seen = useOp("privacy.forget_preview", { subject });
  const [why, setWhy] = useState("");
  const [kept, setKept] = useState<{ what: string; why: string }[] | null>(null);
  const erase = useAction("careers.candidate_erase", {
    quiet: true,
    onSuccess: (out) => {
      if (out.kept.length === 0) {
        toast({ title: t("Everything about them was erased"), tone: "done" });
        onClose();
        go("/careers/people");
      } else setKept(out.kept);
    },
  });
  if (kept)
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && (onClose(), go("/careers/people"))}
        title={t("Everything about them was erased")}
        about={t("Some things were kept on purpose:")}
        actions={
          <Button kind="primary" onClick={() => (onClose(), go("/careers/people"))}>
            {t("Done")}
          </Button>
        }
      >
        <ul className="flex flex-col gap-3 text-sm">
          {kept.map((k) => (
            <li key={k.what}>
              <p className="font-medium">{said(k.what)}</p>
              <p className="mt-0.5 text-fg2 wrap-anywhere">{said(k.why)}</p>
            </li>
          ))}
        </ul>
      </Dialog>
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Erase everything about {name}?", { name: c.name })}
      about={t("This cannot be undone. They are never contacted or added again.")}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="danger"
            busy={erase.isPending}
            why={!seen.data ? t("Still finding everything about them") : !why.trim() && t("Say why first")}
            onClick={() => erase.mutate({ id: c.id, why: why.trim() })}
          >
            {t("Erase for good")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4 text-sm">
        <Load query={seen}>
          {(p) => (
            <section>
              <h3 className="mb-1 font-semibold">{t("What is removed")}</h3>
              <ul className="flex list-disc flex-col gap-1 pl-5">
                <li>
                  {t("What they told us, their preferences, documents and the files they gave or we made")}
                </li>
                {counted(p.copies).map((x) => (
                  <li key={x}>{x}</li>
                ))}
                {p.addresses.length > 0 && (
                  <li>{t("Anything kept under {list}", { list: p.addresses.join(", ") })}</li>
                )}{" "}
              </ul>
            </section>
          )}
        </Load>
        <Field label={t("Why")}>
          <Textarea value={why} onChange={(e) => setWhy(e.target.value)} />
        </Field>
        {erase.error && <ErrorNote error={erase.error} />}
      </div>
    </Dialog>
  );
}
