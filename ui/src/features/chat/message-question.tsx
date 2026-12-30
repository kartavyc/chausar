import { ChatOrigin } from "./decision-chat";
import { Check } from "lucide-react";
import { type FormEvent, useEffect, useId, useState } from "react";
import { type Message, type QuestionPart, asError, useAction, useHas } from "@/engine";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, ErrorNote, Input, cx } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { PlanWords, proposalLines } from "./message-plan";
import { store, useStore } from "@/kit/store";
import { emptyAnswer, type AnswerDraft, useAnswerDraft } from "./question-draft";
import { hasSecretValue } from "./reply-blocks";
import { QuestionCheck, type ReadQuestion, useQuestionReader } from "./question-check";
import { QuestionReaction } from "./question-reaction";

/** A question can also be answered by the agent that requested delegated work. */
type QuestionProps = { part: QuestionPart; reactionScope?: string; message?: Message; fromHome?: boolean };

export function Question(props: QuestionProps) {
  const { part: q, reactionScope } = props;
  const [local] = useState(() => store(null, emptyAnswer));
  if (!reactionScope || !q.id.startsWith("qst_")) return <QuestionCard {...props} draft={local} />;
  const scope = JSON.stringify([reactionScope, q.id, q.text, q.options, q.multiple]);
  return <ChatQuestion key={scope} {...props} scope={scope} />;
}

function ChatQuestion({ scope, ...props }: QuestionProps & { scope: string }) {
  const draft = useAnswerDraft(scope);
  if (props.message && props.part.answer == null && !props.part.gone)
    return <OpenQuestion {...props} message={props.message} draft={draft} />;
  return <QuestionCard {...props} draft={draft} />;
}

function OpenQuestion(props: QuestionProps & { message: Message; draft: AnswerDraft }) {
  const read = useQuestionReader(props.message, props.part, props.fromHome);
  return <QuestionCard {...props} read={read} />;
}

function QuestionCard({
  part: q,
  reactionScope,
  message,
  draft,
  read,
}: QuestionProps & { draft: AnswerDraft; read?: ReadQuestion }) {
  const { actor, mine } = useWho();
  const answer = useAction("messages.answer", { quiet: true });
  // A plan is put by the engine itself, and only the owner's yes starts the work.
  const plan = q.id.startsWith("pln");
  const ordinary = q.id.startsWith("qst_");
  const options = [...new Set(q.options?.filter((o) => o.trim() && !(ordinary && hasSecretValue(o))))];
  const heading = useId();
  // Review this question's snapshot, even if the live plan has since changed.
  const planLines = plan ? proposalLines(q.text) : undefined;
  const owner = useOwner();
  // Only a writable, open chat supplies a reader scope. A device can have
  // messages.answer in general but only view access to this agent.
  const canRead = useMay("messages.get");
  const may =
    useMay("messages.answer") && ((ordinary && !!reactionScope && canRead) || (plan && owner === true));
  const hasAnswer = useHas("messages.answer");
  const { picked, own, sending, sent, error, checked, unverified } = useStore(draft);
  const privateAnswer = ordinary && hasSecretValue(own);
  const done = q.answer ?? (q.gone ? null : sent) ?? null;
  const reviewed = ordinary && (done !== null || !!q.gone);
  const by = q.answer != null ? q.answered_by : undefined;
  const check =
    ordinary &&
    !checked &&
    (unverified ||
      (error && ["uncertain", "timeout", "not_found", "not_allowed_now", "conflict"].includes(error.code)));
  useEffect(() => {
    if (q.answer != null || q.gone) draft.set(emptyAnswer);
  }, [draft, q.answer, q.gone]);
  const send = async (text: string) => {
    if (
      !may ||
      !hasAnswer ||
      !text.trim() ||
      (ordinary && hasSecretValue(text)) ||
      done !== null ||
      q.gone ||
      check ||
      draft.get().sending ||
      draft.get().sent
    )
      return;
    draft.set((d) => ({ ...d, sending: true, error: undefined, unverified: false }));
    try {
      if (read) {
        const status = await read();
        if (!draft.get().sending) return;
        if (status === "changed") {
          draft.set(emptyAnswer);
          return;
        }
        if (status !== "open") {
          draft.set((d) => ({ ...d, sending: false, checked: false, unverified: true }));
          return;
        }
      }
      await answer.mutateAsync({ id: q.id, answer: text });
      draft.set((d) => (d.sending ? { ...emptyAnswer, sent: text } : d));
    } catch (e) {
      draft.set((d) => (d.sending ? { ...d, sending: false, checked: false, error: asError(e) } : d));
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
        reviewed
          ? "mt-2 border-l-2 border-line-strong py-0.5 pl-3"
          : "my-3 rounded-lg border bg-surface p-4 narrow:p-3",
        !reviewed &&
          (done === null && !q.gone
            ? "border-line-strong shadow-[0_2px_6px_rgb(0_0_0/0.04)]"
            : "border-line"),
      )}
    >
      {ordinary && message?.sender.kind === "agent" && (
        <p className={reviewed ? "sr-only" : "mb-1 text-sm wrap-anywhere text-fg2"}>
          {!reviewed && <ChatOrigin />}
          <span className="block">{actor(message.sender, { asking: true })}</span>
        </p>
      )}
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
      {ordinary && done !== null ? (
        <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5">
          <span className="inline-flex min-w-0 items-center gap-1 text-sm wrap-anywhere text-fg2">
            <Check size={15} aria-hidden className="shrink-0 text-accent-strong" />
            {by
              ? mine(by)
                ? t("You answered")
                : t("Answered by {name}", { name: actor(by, { asking: true }) })
              : t("Question answered")}
          </span>
          {/* The saved answer is one string. Commas may be part of an option or a typed reply. */}
          <bdi className="min-w-0 font-medium whitespace-pre-wrap wrap-anywhere">{done}</bdi>
        </p>
      ) : done !== null ? (
        <p className="mt-1 wrap-anywhere text-fg2">
          {q.answered_by?.kind === "agent" && (
            <span className="font-medium">{actor(q.answered_by, { asking: true })} · </span>
          )}
          {plan ? t(done) : done}
        </p>
      ) : q.gone ? (
        // Taken back by the engine: another plan came, or none is needed. It answers no yes now.
        <p className="mt-1 text-sm text-fg2">{said(q.gone)}</p>
      ) : !may || !hasAnswer ? (
        <p className="mt-1 text-sm text-mute">
          {plan
            ? t("Waiting for the owner's yes to this plan.")
            : t("Waiting for an answer from someone who works here.")}
        </p>
      ) : check && read ? (
        <QuestionCheck read={read} draft={draft} />
      ) : (
        <form onSubmit={submit} className="mt-3 flex flex-col gap-3">
          {ordinary && (
            <p className="text-sm text-fg2">
              {t("Your answer goes in this chat. It does not approve any action.")}
            </p>
          )}
          {ordinary && options.length > 0 && (
            <p className="text-sm text-fg2">
              {q.multiple
                ? t("Choose as many as you like. You can add your own answer too.")
                : t("Choose an option to answer now, or write your own answer.")}
            </p>
          )}
          {options.length > 0 && (
            <div className={cx("flex gap-2", q.multiple ? "flex-col" : "flex-wrap")}>
              {options.map((o) =>
                q.multiple ? (
                  <Checkbox
                    key={o}
                    label={o}
                    checked={picked.includes(o)}
                    disabled={sending}
                    onChange={(on) =>
                      draft.set((d) => ({
                        ...d,
                        picked: on ? [...d.picked, o] : d.picked.filter((x) => x !== o),
                      }))
                    }
                  />
                ) : (
                  <Button
                    key={o}
                    className="h-auto! min-h-8 max-w-full whitespace-normal! wrap-anywhere"
                    disabled={sending}
                    onClick={() => void send(o)}
                  >
                    {plan ? t(o) : o}
                  </Button>
                ),
              )}
            </div>
          )}
          <div className="flex min-w-0 flex-wrap gap-2">
            <Input
              className="min-w-0 flex-1 basis-32"
              value={own}
              aria-invalid={privateAnswer || undefined}
              disabled={sending}
              onChange={(e) => draft.set({ picked, own: e.target.value })}
              aria-label={t("Your answer")}
              placeholder={
                plan
                  ? t("Or say what to change")
                  : options.length && !q.multiple
                    ? t("Or say it your way")
                    : t("Your answer")
              }
            />
            <Button
              type="submit"
              kind="primary"
              busy={sending}
              disabled={!!sending || privateAnswer || (!picked.length && !own.trim())}
            >
              {t("Answer")}
            </Button>
          </div>
          {privateAnswer && (
            <p role="alert" className="text-sm text-fail">
              {t("Remove private keys, tokens or passwords from your answer.")}
            </p>
          )}
          {checked && (unverified || error?.code === "uncertain" || error?.code === "timeout") ? (
            <p role="status" className="text-sm text-fg2">
              {t("This question is still open. Review your answer before sending it again.")}
            </p>
          ) : (
            error && <ErrorNote error={error} />
          )}
          {reactionScope && ordinary && (
            <QuestionReaction question={q.text} busy={!!sending} onAnswer={send} />
          )}
        </form>
      )}
    </div>
  );
}
