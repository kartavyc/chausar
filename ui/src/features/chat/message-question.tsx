import { type FormEvent, useId, useRef, useState } from "react";
import { type QuestionPart, useAction, useHas } from "@/engine";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Input, cx } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { PlanWords, proposalLines } from "./message-plan";
import { QuestionReaction } from "./question-reaction";

/** A question can also be answered by the agent that requested delegated work. */
export function Question({ part: q, reactionScope }: { part: QuestionPart; reactionScope?: string }) {
  const { actor } = useWho();
  const options = q.options ?? [];
  const answer = useAction("messages.answer");
  // A plan is put by the engine itself, and only the owner's yes starts the work.
  const plan = q.id.startsWith("pln");
  const ordinary = q.id.startsWith("qst_");
  const heading = useId();
  // Review this question's snapshot, even if the live plan has since changed.
  const planLines = plan ? proposalLines(q.text) : undefined;
  const owner = useOwner();
  const may = useMay("messages.answer") && (!plan || owner === true);
  const hasAnswer = useHas("messages.answer");
  const [picked, setPicked] = useState<string[]>([]);
  const [own, setOwn] = useState("");
  const sending = useRef(false);
  const done = q.answer ?? (answer.isSuccess ? answer.variables.answer : null);
  const send = async (text: string) => {
    if (!may || done !== null || q.gone || sending.current) return;
    sending.current = true;
    try {
      await answer.mutateAsync({ id: q.id, answer: text });
    } catch {
      // The usual answer action reports the engine's error.
    } finally {
      sending.current = false;
    }
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const all = [...picked, own.trim()].filter(Boolean);
    if (all.length) void send(all.join(", "));
  };
  return (
    <div
      role={plan || ordinary ? "region" : undefined}
      aria-labelledby={plan || ordinary ? heading : undefined}
      data-chat-question={ordinary ? q.id : undefined}
      tabIndex={ordinary ? -1 : undefined}
      className={cx(
        "my-3 rounded-lg border bg-surface p-4 narrow:p-3",
        done === null && !q.gone ? "border-line-strong shadow-[0_2px_6px_rgb(0_0_0/0.04)]" : "border-line",
      )}
    >
      {plan ? (
        <>
          <p id={heading} className="font-semibold">
            {t("Start with this plan?")}
          </p>
          {planLines ? (
            <>
              <ol className="my-2 list-decimal space-y-1.5 ps-5 text-fg2 marker:text-mute">
                {planLines.map((line) => (
                  <li key={line}>
                    <PlanWords text={line.replace(/^\d+\. /, "")} />
                  </li>
                ))}
              </ol>
              <details className="text-sm text-fg2">
                <summary className="w-fit cursor-pointer">{t("Show source")}</summary>
                <p className="mt-1 whitespace-pre-wrap wrap-anywhere">{planLines.join("\n")}</p>
              </details>
            </>
          ) : (
            <p dir="auto" className="my-2 whitespace-pre-wrap wrap-anywhere">
              {q.text}
            </p>
          )}
          <p className="mt-1 text-sm text-mute">
            {t("After your yes it may do anything it is allowed to do, not only these steps.")}
          </p>
        </>
      ) : (
        <p id={ordinary ? heading : undefined} dir="auto" className="font-semibold wrap-anywhere">
          {q.text}
        </p>
      )}
      {done !== null ? (
        <p className="mt-1 wrap-anywhere text-fg2">
          {q.answered_by?.kind === "agent" && (
            <span className="font-medium">{actor(q.answered_by, { asking: true })} · </span>
          )}
          {plan ? t(done) : done}
        </p>
      ) : q.gone ? (
        // Taken back by the engine: another plan came, or none is needed. It answers no yes now.
        <p className="mt-1 text-sm text-fg2">{said(q.gone)}</p>
      ) : !may ? (
        <p className="mt-1 text-sm text-mute">
          {plan
            ? t("Waiting for the owner's yes to this plan.")
            : t("Waiting for an answer from someone who works here.")}
        </p>
      ) : (
        <form onSubmit={submit} className="mt-3 flex flex-col gap-3">
          {options.length > 0 && (
            <div className={cx("flex gap-2", q.multiple ? "flex-col" : "flex-wrap")}>
              {options.map((o) =>
                q.multiple ? (
                  <Checkbox
                    key={o}
                    label={o}
                    checked={picked.includes(o)}
                    disabled={answer.isPending}
                    onChange={(on) => setPicked((l) => (on ? [...l, o] : l.filter((x) => x !== o)))}
                  />
                ) : (
                  <Button
                    key={o}
                    className="h-auto! min-h-8 max-w-full whitespace-normal! wrap-anywhere"
                    disabled={answer.isPending}
                    onClick={() => void send(o)}
                  >
                    {plan ? t(o) : o}
                  </Button>
                ),
              )}
            </div>
          )}
          <div className="flex gap-2">
            <Input
              value={own}
              disabled={answer.isPending}
              onChange={(e) => setOwn(e.target.value)}
              aria-label={t("Your answer")}
              placeholder={
                plan
                  ? t("Or say what to change")
                  : options.length
                    ? t("Or say it your way")
                    : t("Your answer")
              }
            />
            <Button type="submit" kind="primary" busy={answer.isPending} disabled={answer.isPending}>
              {t("Answer")}
            </Button>
          </div>
          {hasAnswer && reactionScope && ordinary && (
            <QuestionReaction
              key={JSON.stringify([reactionScope, q.id, q.text, q.options, q.multiple])}
              question={q.text}
              busy={answer.isPending}
              onAnswer={send}
            />
          )}
        </form>
      )}
    </div>
  );
}
