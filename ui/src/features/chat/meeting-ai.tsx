import { useState } from "react";
import type { MeetingAi, MeetingAnswer, MeetingSummary, MeetingTranscript, MeetingUsage } from "@/contracts";
import { useCall } from "@/engine";
import { dollars } from "@/features/settings/usage-dates";
import { language, t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Textarea } from "@/kit";
import { useRequest } from "./meeting-request";

// One yes pays for one draft. The AI is named before any meeting words leave.
function useConsent(id: string) {
  const call = useCall();
  const [ai, setAi] = useState<MeetingAi>();
  const [agreed, agree] = useState(false);
  const request = useRequest();
  function review() {
    void request.run(async () => {
      agree(false);
      setAi(await call("meetings.review_ai", { id }));
    });
  }
  /** Spends the yes, whatever happens next. */
  function spend(work: (review: string) => Promise<void>) {
    if (!ai || !agreed) return;
    void request.run(async () => {
      agree(false);
      try {
        await work(ai.review);
      } catch (e) {
        setAi(undefined);
        throw e;
      }
    });
  }
  return { ...request, ai, agreed, agree, review, spend };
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
  const call = useCall();
  const consent = useConsent(id);
  const [line, choose] = useState<string>();
  const [pasted, paste] = useState("");
  const [draft, setDraft] = useState<MeetingAnswer>();
  const questions = transcript?.lines.filter((l) => l.ask) ?? [];
  const chosen = questions.find((l) => l.ask === line)?.ask;
  const question = pasted.trim();
  function write() {
    if (!chosen && !question) return;
    setDraft(undefined);
    consent.spend(async (ai_review) => {
      const source = chosen ? { line: chosen } : { pasted: question };
      setDraft(await call("meetings.draft_answer", { id, ai_review, confirm_cost: true, ...source }));
    });
  }
  return (
    <section className="flex flex-col gap-2">
      <h3 className="font-semibold">{t("Answer a participant")}</h3>
      {questions.length ? (
        <div role="group" aria-label={t("Questions that name Chausar")} className="max-h-48 overflow-auto">
          {questions.map((l, index) => (
            <button
              key={index}
              type="button"
              aria-pressed={l.ask === chosen}
              disabled={consent.busy}
              className="block w-full rounded-md p-2 text-left wrap-anywhere hover:bg-hover aria-pressed:bg-wash"
              onClick={() => {
                choose(l.ask ?? undefined);
                paste("");
                setDraft(undefined);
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
          disabled={consent.busy}
          onChange={(e) => {
            paste(e.target.value);
            choose(undefined);
            setDraft(undefined);
          }}
        />
      </Field>
      {(chosen || question) && (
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
    </section>
  );
}

/** Offered after the call. Adds to the private notes and never replaces what is there. */
export function SummaryDraft({ id, add }: { id: string; add?: (text: string) => void }) {
  const call = useCall();
  const consent = useConsent(id);
  const [summary, setSummary] = useState<MeetingSummary>();
  const [added, mark] = useState(false);
  function write() {
    consent.spend(async (ai_review) => {
      const next = await call("meetings.summarize", {
        id,
        ai_review,
        confirm_cost: true,
        language: language(),
      });
      mark(false);
      setSummary(next);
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
          <p className="text-sm">
            {t("No summary was added. Your notes are unchanged, and you can still mark excerpts.")}
          </p>
        </>
      )}
      {summary && (
        <div className="flex flex-col gap-2 rounded-md bg-wash p-2">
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
