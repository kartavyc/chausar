import { useMemo, useState, type ReactNode } from "react";
import type {
  MeetingAi,
  MeetingAnswer,
  MeetingLanguage,
  MeetingSummary,
  MeetingTranscript,
  MeetingUsage,
} from "@/contracts";
import { useCall } from "@/engine";
import { dollars } from "@/features/settings/usage-dates";
import { language, t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Textarea } from "@/kit";
import { meetingQuotes } from "./meeting-quotes";
import { useRequest } from "./meeting-request";

export type AnswerSource = { line: string } | { pasted: string };
type Source = AnswerSource | { summary: MeetingLanguage };
type Review = MeetingAi & { words: string };

/**
 * One yes pays for one draft of exactly what was reviewed. `seen` is everything the review was made
 * from: when any of it changes, the review and its yes are gone, also if it changes back.
 */
function useConsent(id: string, source: Source, seen: unknown[]) {
  const call = useCall();
  const [reviewed, setReviewed] = useState<{ ai: Review; context: unknown[] }>();
  const [agreed, agree] = useState(false);
  const [context, setContext] = useState(seen);
  const request = useRequest();
  const [attempt, setAttempt] = useState<unknown[]>();
  if (seen.some((value, i) => !Object.is(value, context[i]))) {
    setContext(seen);
    setAttempt(undefined);
    setReviewed(undefined);
    agree(false);
  }
  // A review that was still on its way when something changed is for the old words.
  const ai = reviewed?.context === context ? reviewed.ai : undefined;
  function review() {
    void request.run(async () => {
      setAttempt(context);
      agree(false);
      const input = { id, ...source };
      const shown = await call("meetings.review_ai", input);
      if (!("words" in shown) || typeof shown.words !== "string") {
        throw new Error(t("The AI review did not include the meeting words."));
      }
      setReviewed({ ai: { ...shown, words: shown.words }, context });
    });
  }
  /** Spends the review and its yes, whatever happens next. */
  function spend(work: (review: string) => Promise<void>) {
    if (!ai || !agreed) return;
    void request.run(async () => {
      agree(false);
      try {
        await work(ai.review);
      } finally {
        setReviewed(undefined);
      }
    });
  }
  return {
    ...request,
    error: attempt === context ? request.error : undefined,
    ai,
    agreed: !!ai && agreed,
    agree,
    review,
    spend,
    context,
  };
}

function Consent({ consent }: { consent: ReturnType<typeof useConsent> }) {
  const { ai, agreed, agree, review, busy } = consent;
  if (!ai)
    return (
      <Button className="self-start" size="sm" busy={busy} onClick={review}>
        {t("Review AI and cost")}
      </Button>
    );
  return (
    <>
      <p className="text-sm wrap-anywhere">
        {t("AI for this draft")} · {[ai.provider, ai.model].filter(Boolean).join(" · ")}
      </p>
      <div role="group" aria-label={t("Meeting words to send")} className="rounded-md bg-wash p-2 text-sm">
        <p className="font-medium text-fg2">{t("Meeting words to send")}</p>
        <p className="max-h-48 overflow-auto whitespace-pre-wrap wrap-anywhere">{ai.words}</p>
      </div>
      <Checkbox
        checked={agreed}
        disabled={busy}
        onChange={agree}
        label={t("Send these meeting words to this AI and approve its charge for one draft.")}
      />
    </>
  );
}

function Cost({ usage }: { usage: MeetingUsage }) {
  const cost = dollars(usage.cost_micros);
  return (
    <p className="text-sm text-fg2">
      {cost ? t("Estimated AI cost: {cost}", { cost }) : t("The AI did not report a cost.")}
    </p>
  );
}

/** A draft for the reply box. Only the reply's own approval can send it. */
export function AnswerDraft({
  id,
  participant,
  transcript,
  use,
}: {
  id: string;
  participant: string;
  transcript?: MeetingTranscript;
  use: (message: string) => void;
}) {
  const [line, choose] = useState<string>();
  const [pasted, paste] = useState("");
  const questions = transcript?.lines.filter((l) => l.ask) ?? [];
  const chosen = questions.find((l) => l.ask === line)?.ask;
  const question = pasted.trim();
  const source = chosen ? { line: chosen } : question ? { pasted: question } : undefined;
  return (
    <section className="flex flex-col gap-2">
      <h3 className="font-semibold">{t("Answer a participant")}</h3>
      <ReviewAnswer id={id} participant={participant} source={source} transcript={transcript} use={use}>
        {(busy) => (
          <>
            {questions.length ? (
              <div
                role="group"
                aria-label={t("Questions that name Chausar")}
                className="max-h-48 overflow-auto"
              >
                {questions.map((l, index) => (
                  <button
                    key={index}
                    type="button"
                    aria-pressed={l.ask === chosen}
                    disabled={busy}
                    className="block w-full rounded-md p-2 text-left wrap-anywhere hover:bg-hover aria-pressed:bg-wash"
                    onClick={() => {
                      choose(l.ask ?? undefined);
                      paste("");
                    }}
                  >
                    <span className="block text-sm font-medium text-fg2">
                      {l.name || t("Speaker {number}", { number: l.participant_id })}
                    </span>
                    {l.text}
                  </button>
                ))}
              </div>
            ) : (
              <p className="text-sm text-fg2">
                {transcript
                  ? t("No line in this transcript names Chausar.")
                  : t("Review the transcript to find questions that name Chausar.")}
              </p>
            )}
            <Field
              label={t("Or paste a question")}
              hint={t("Chausar does not read the meeting chat. Copy a chat question here.")}
            >
              <Textarea
                value={pasted}
                maxLength={2000}
                maxRows={4}
                autoComplete="off"
                disabled={busy}
                onChange={(e) => {
                  paste(e.target.value);
                  choose(undefined);
                }}
              />
            </Field>
          </>
        )}
      </ReviewAnswer>
    </section>
  );
}

export function ReviewAnswer({
  id,
  participant,
  source,
  transcript,
  use,
  children,
}: {
  id: string;
  participant: string;
  source?: AnswerSource;
  transcript?: MeetingTranscript;
  use: (message: string) => void;
  children?: (busy: boolean) => ReactNode;
}) {
  const call = useCall();
  const [result, setResult] = useState<{ answer: MeetingAnswer; context: unknown[] }>();
  const line = source && "line" in source ? source.line : undefined;
  const pasted = source && "pasted" in source ? source.pasted : undefined;
  const consent = useConsent(id, source ?? { pasted: "" }, [id, participant, line, pasted, transcript]);
  const draft = consent.context === result?.context ? result.answer : undefined;
  function write() {
    if (!source) return;
    setResult(undefined);
    consent.spend(async (ai_review) => {
      const answer = await call("meetings.draft_answer", { id, ai_review, confirm_cost: true, ...source });
      setResult({ answer, context: consent.context });
    });
  }
  return (
    <>
      {children?.(consent.busy)}
      {source && (
        <>
          <Consent consent={consent} />
          {consent.ai && (
            <Button className="self-start" busy={consent.busy} disabled={!consent.agreed} onClick={write}>
              {t("Draft an answer")}
            </Button>
          )}
        </>
      )}
      {consent.error && <ErrorNote error={consent.error} />}
      {draft?.participant === participant && (
        <div className="flex flex-col gap-2 rounded-md bg-wash p-2">
          <p className="text-sm font-medium">{t("AI draft. Check the facts before using it.")}</p>
          <p className="wrap-anywhere">{draft.message}</p>
          <Cost usage={draft.usage} />
          <Button className="self-start" size="sm" onClick={() => use(draft.message)}>
            {t("Put in reply box")}
          </Button>
        </div>
      )}
    </>
  );
}

/** Offered after the call. Adds to the private notes and never replaces what is there. */
export function SummaryDraft({
  id,
  transcript,
  add,
}: {
  id: string;
  transcript: MeetingTranscript;
  add?: (text: string) => void;
}) {
  const call = useCall();
  const written = language();
  const consent = useConsent(id, { summary: written }, [id, written, transcript]);
  const [result, setResult] = useState<{ summary: MeetingSummary; context: unknown[] }>();
  const [preview, setPreview] = useState<unknown[]>();
  const idle = !consent.busy && !consent.ai;
  const summary = idle && !consent.error && result?.context === consent.context ? result.summary : undefined;
  // A changed review or a loss of access must not turn into a suggestion to save old words.
  const fallback = consent.error
    ? ["missing", "unavailable", "timeout", "rate_limited", "budget_exceeded", "not_allowed_now"].includes(
        consent.error.code,
      )
    : preview === consent.context;
  const [added, mark] = useState(false);
  function write() {
    consent.spend(async (ai_review) => {
      setResult(undefined);
      const next = await call("meetings.summarize", {
        id,
        ai_review,
        confirm_cost: true,
        language: written,
      });
      mark(false);
      setResult({ summary: next, context: consent.context });
    });
  }
  function keep() {
    if (!summary || !add) return;
    const warning = summary.incomplete ? t("This summary covers only part of the meeting.") + "\n" : "";
    add(t("AI summary draft") + "\n" + warning + summary.text);
    mark(true);
  }
  return (
    <section className="flex flex-col gap-2 border-t border-line pt-3">
      <h3 className="font-semibold">{t("Summary draft")}</h3>
      <Consent consent={consent} />
      {consent.ai && (
        <Button className="self-start" busy={consent.busy} disabled={!consent.agreed} onClick={write}>
          {t("Draft a summary")}
        </Button>
      )}
      {consent.error && (
        <>
          <ErrorNote error={consent.error} />
          <p className="text-sm">{t("No summary was added.")}</p>
        </>
      )}
      {idle && !summary && fallback && <QuoteDraft transcript={transcript} add={add} />}
      {idle && !summary && !fallback && !consent.error && (
        <Button className="self-start" size="sm" onClick={() => setPreview(consent.context)}>
          {t("Preview excerpts without AI")}
        </Button>
      )}
      {summary && (
        <div className="flex flex-col gap-2 rounded-md bg-wash p-2">
          <p className="text-sm font-medium">{t("AI draft. Check the facts before using it.")}</p>
          {summary.incomplete && <p role="alert">{t("This summary covers only part of the meeting.")}</p>}
          <p className="max-h-72 overflow-auto whitespace-pre-wrap wrap-anywhere">{summary.text}</p>
          <Cost usage={summary.usage} />
          <Button className="self-start" size="sm" disabled={!add || added} onClick={keep}>
            {added ? t("Added. Save your private notes to keep it.") : t("Add to private notes")}
          </Button>
        </div>
      )}
    </section>
  );
}

function QuoteDraft({ transcript, add }: { transcript: MeetingTranscript; add?: (text: string) => void }) {
  const [added, mark] = useState(false);
  const quotes = useMemo(() => meetingQuotes(transcript), [transcript]);
  if (!quotes) return null;
  return (
    <div className="flex flex-col gap-2 rounded-md bg-wash p-2">
      <p tabIndex={0} className="max-h-64 overflow-auto whitespace-pre-wrap wrap-anywhere">
        {quotes}
      </p>
      <Button
        className="self-start"
        size="sm"
        disabled={!add || added}
        onClick={() => {
          if (!add || added) return;
          add(quotes);
          mark(true);
        }}
      >
        {added ? t("Added. Save your private notes to keep it.") : t("Add excerpts to private notes")}
      </Button>
    </div>
  );
}
