/**
 * The shortlist a person gets and their answers to it. The engine picks the roles in a fixed order
 * and checks every rule again; the owner puts the list in front of them and records what they said.
 */
import { useState } from "react";
import type { AnswerKind, Decline, Opportunity, Shortlist } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Input, Select, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";

const DECLINE: Record<Decline, string> = {
  wrong_work: "Not the work they want",
  wrong_level: "Wrong level",
  wrong_city: "Wrong city",
  pay_too_low: "Pay too low",
  already_applied: "They already applied",
  not_this_company: "Not this company",
  other: "Something else",
};

/** Buttons beside a person's jobs: make a list, or note that they want something else. */
export function ShortlistTools({ candidate }: { candidate: string }) {
  const can = useCan();
  const [open, setOpen] = useState<"" | "build" | "refine">("");
  return (
    <>
      {!open && (
        <div className="flex gap-1.5">
          {can("careers.shortlist_refine") && (
            <Button size="sm" kind="ghost" onClick={() => setOpen("refine")}>
              {t("They want something else")}
            </Button>
          )}
          {can("careers.shortlist_build") && (
            <Button size="sm" onClick={() => setOpen("build")}>
              {t("Make a shortlist")}
            </Button>
          )}
        </div>
      )}
      {open === "build" && <Build candidate={candidate} onClose={() => setOpen("")} />}
      {open === "refine" && <Refine candidate={candidate} onClose={() => setOpen("")} />}
    </>
  );
}

function Build({ candidate, onClose }: { candidate: string; onClose: () => void }) {
  const [count, setCount] = useState("5");
  const [made, setMade] = useState<Shortlist | null>(null);
  const build = useAction("careers.shortlist_build", { quiet: true, onSuccess: (s) => setMade(s) });
  return (
    <div className="mb-4 flex w-full flex-col gap-3 rounded-md border border-line px-3 py-3">
      {made ? (
        <>
          <p>
            {made.roles.length
              ? t("{n} jobs are on their list now. Each waits for their answer.", { n: made.roles.length })
              : t("No job passed every rule, so nothing was put in front of them.")}
          </p>
          {made.left_out.length > 0 && (
            <div>
              <p className="text-sm text-mute">{t("Left out, and why")}</p>
              <ul className="flex list-disc flex-col gap-0.5 pl-5 text-sm">
                {made.left_out.map((r, i) => (
                  <li key={i}>{said(r.text)}</li>
                ))}
              </ul>
            </div>
          )}
          <div>
            <Button size="sm" onClick={onClose}>
              {t("Done")}
            </Button>
          </div>
        </>
      ) : (
        <>
          <p className="text-sm text-fg2">
            {t(
              "The best graded jobs that pass every rule, in a fixed order. Not while an earlier list is unanswered.",
            )}
          </p>
          <Field label={t("How many, up to 10")}>
            <Input
              inputMode="numeric"
              className="w-20"
              value={count}
              onChange={(e) => setCount(e.target.value)}
            />
          </Field>
          {build.error && <ErrorNote error={build.error} />}
          <div className="flex gap-2">
            <Button
              kind="primary"
              busy={build.isPending}
              onClick={() =>
                build.mutate({
                  candidate_id: candidate,
                  count: Math.min(10, Math.max(1, Number(count) || 5)),
                })
              }
            >
              {t("Make the list")}
            </Button>
            <Button kind="ghost" onClick={onClose}>
              {t("Cancel")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

function Refine({ candidate, onClose }: { candidate: string; onClose: () => void }) {
  const [words, setWords] = useState("");
  const refine = useAction("careers.shortlist_refine", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Their list is set aside"), tone: "done" });
      onClose();
    },
  });
  return (
    <div className="mb-4 flex w-full flex-col gap-3 rounded-md border border-line px-3 py-3">
      <Field
        label={t("What they want instead, in their words")}
        hint={t("Every job waiting for their answer is set aside, and you are asked what to look for.")}
      >
        <Textarea autoFocus value={words} onChange={(e) => setWords(e.target.value)} />
      </Field>
      {refine.error && <ErrorNote error={refine.error} />}
      <div className="flex gap-2">
        <Button
          kind="primary"
          busy={refine.isPending}
          why={!words.trim() && t("Write what they said first")}
          onClick={() => refine.mutate({ candidate_id: candidate, words: words.trim() })}
        >
          {t("Keep it")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </div>
  );
}

/** Their answer about one job on the list. */
export function Answer({ o }: { o: Opportunity }) {
  const can = useCan();
  const [kind, setKind] = useState<AnswerKind>("accept");
  const [reason, setReason] = useState<Decline>("wrong_work");
  const [words, setWords] = useState("");
  const answer = useAction("careers.shortlist_answer", {
    quiet: true,
    onSuccess: () => toast({ title: t("Their answer is kept"), tone: "done" }),
  });
  if (!can("careers.shortlist_answer")) return null;
  const undo = o.state === "declined" || o.state === "accepted";
  if (!undo && o.state !== "shown") return null;
  if (undo)
    return (
      <section className="flex flex-col gap-2 border-t border-line pt-5">
        <p className="text-sm text-fg2">{t("They changed their mind?")}</p>
        {answer.error && <ErrorNote error={answer.error} />}
        <div>
          <Button
            busy={answer.isPending}
            onClick={() => answer.mutate({ opportunity_id: o.id, answer: "undo" })}
          >
            {t("Undo their answer")}
          </Button>
        </div>
      </section>
    );
  return (
    <section className="flex flex-col gap-3 border-t border-line pt-5" aria-label={t("Their answer")}>
      <h3 className="font-semibold">{t("Their answer")}</h3>
      <Field label={t("They said")}>
        <Select
          value={kind}
          onChange={(v) => setKind(v as AnswerKind)}
          options={[
            { value: "accept", label: t("Yes, go for it") },
            { value: "decline", label: t("No") },
            { value: "ask", label: t("They have a question") },
          ]}
        />
      </Field>
      {kind === "decline" && (
        <Field
          label={t("Why not")}
          hint={t("A job they said no to is never offered again unless they undo it.")}
        >
          <Select
            value={reason}
            onChange={(v) => setReason(v as Decline)}
            options={(Object.keys(DECLINE) as Decline[]).map((k) => ({ value: k, label: t(DECLINE[k]) }))}
          />
        </Field>
      )}
      <Field label={t("Their words")} optional={kind !== "ask"}>
        <Textarea value={words} onChange={(e) => setWords(e.target.value)} />
      </Field>
      {answer.error && <ErrorNote error={answer.error} />}
      <div>
        <Button
          kind="primary"
          busy={answer.isPending}
          why={kind === "ask" && !words.trim() && t("Write their question first")}
          onClick={() =>
            answer.mutate({
              opportunity_id: o.id,
              answer: kind,
              reason: kind === "decline" ? reason : null,
              words: words.trim() || null,
            })
          }
        >
          {t("Keep their answer")}
        </Button>
      </div>
    </section>
  );
}
