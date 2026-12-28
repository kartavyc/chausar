import { useCallback, useEffect, useRef, useState } from "react";
import type { PhoneCall, PhoneLanguage, PhoneReview } from "@/contracts";
import { type OpName, asError, useCall, useOp, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input } from "@/kit";
import type { EngineError } from "@/engine";

const ops = {
  available: "phone.conversation_available",
  status: "phone.conversation_status",
  review: "phone.reply_review",
  answer: "phone.reply",
  close: "phone.conversation_close",
} as const;

export type ConversationReview = PhoneReview & {
  callback_origin?: string | null;
  conversation_prompts?: { disclosure: string; opt_in: string; listen: string } | null;
};

export type ConversationKey = { line_id: string; review_id: string };
type Status =
  | { state: "waiting_for_consent" }
  | { state: "waiting_for_reply" }
  | { state: "reply_ready"; text: string; remaining_ms: number };

type ReplyReview = {
  id: string;
  call_id: string;
  recipient: string;
  language: PhoneLanguage;
  request: { key: ConversationKey; message: string };
};

export function usePhoneConversationAvailable() {
  const { data } = useOperations();
  const supported = Object.values(ops).every((op) => data?.has(op));
  const check = useOp(ops.available as OpName, {}, { enabled: supported });
  return supported && !check.error && check.data === true;
}

export function ConversationDisclosure({ review }: { review: ConversationReview }) {
  const prompts = review.conversation_prompts;
  if (!prompts) return null;
  return (
    <div className="space-y-2 text-sm">
      <p>{t("Twilio asks for consent and transcribes one short reply only after the caller presses 1.")}</p>
      <blockquote
        lang={review.request.language === "hindi" ? "hi" : "en"}
        className="border-l-2 border-line-strong pl-3"
      >
        <p>{prompts.disclosure}</p>
        <p>{prompts.opt_in}</p>
        <p>{prompts.listen}</p>
      </blockquote>
      <p className="text-fg2">
        {t(
          "The reply is kept briefly in this private panel. Twilio processes the speech and may charge extra. Only you can review and confirm a response on the same call.",
        )}
      </p>
    </div>
  );
}

type View = Status | "loading" | "closed" | "sending" | "sent";

export function PhoneConversation({
  target,
  callEnded = false,
  close,
  updated,
}: {
  target: ConversationKey;
  callEnded?: boolean;
  close: () => void;
  updated: (call: PhoneCall) => void;
}) {
  const call = useCall();
  // These operations are typed locally until the shared contracts are regenerated.
  const invoke = useCallback(
    <T,>(operation: (typeof ops)[keyof typeof ops], input: object, signal?: AbortSignal) =>
      call(operation as OpName, input as never, signal) as Promise<T>,
    [call],
  );
  const { line_id, review_id } = target;
  const [view, setView] = useState<View>("loading");
  const [draft, setDraft] = useState("");
  const [review, setReview] = useState<ReplyReview>();
  const [error, setError] = useState<EngineError>();
  const [reviewing, setReviewing] = useState(false);
  const [ended, setEnded] = useState(callEnded);
  const polling = useRef<AbortController | null>(null);
  const action = useRef<AbortController | null>(null);
  const teardown = useRef<
    { invoke: typeof invoke; key: ConversationKey; timer: ReturnType<typeof setTimeout> } | undefined
  >(undefined);

  // A later history response can lag behind the terminal observation.
  if (callEnded && !ended) {
    setEnded(true);
    setReview(undefined);
    setReviewing(false);
    setDraft("");
    setError(undefined);
    if (view !== "sent") setView("closed");
  }

  useEffect(() => {
    const key = { line_id, review_id };
    const pending = teardown.current;
    if (
      pending?.invoke === invoke &&
      pending.key.line_id === line_id &&
      pending.key.review_id === review_id
    ) {
      clearTimeout(pending.timer);
    }
    teardown.current = undefined;
    if (ended) {
      void invoke(ops.close, key).catch(() => {});
      return;
    }
    const controller = new AbortController();
    polling.current = controller;
    let timer: ReturnType<typeof setTimeout>;
    let expiry: ReturnType<typeof setTimeout>;

    function end(failure?: EngineError) {
      if (controller.signal.aborted) return;
      controller.abort();
      action.current?.abort();
      setReview(undefined);
      setReviewing(false);
      setDraft("");
      setView("closed");
      setError(failure);
      void invoke(ops.close, key).catch(() => {});
    }

    async function poll() {
      if (controller.signal.aborted) return;
      const before = performance.now();
      try {
        const status = await invoke<Status | null>(ops.status, key, controller.signal);
        if (controller.signal.aborted) return;
        if (!status) {
          end();
          return;
        }
        if (status.state === "reply_ready") {
          const remaining = status.remaining_ms - (performance.now() - before);
          if (remaining <= 0) {
            end();
            return;
          }
          clearTimeout(expiry);
          expiry = setTimeout(() => end(), remaining);
        }
        setView(status);
        timer = setTimeout(() => void poll(), 1_000);
      } catch (reason) {
        if (!controller.signal.aborted) end(asError(reason));
      }
    }

    void poll();
    return () => {
      controller.abort();
      action.current?.abort();
      clearTimeout(timer);
      clearTimeout(expiry);
      // React can immediately remount effects in development. Revoke only
      // after a real unmount, or when the engine or call binding changes.
      const cleanup = setTimeout(() => void invoke(ops.close, key).catch(() => {}), 0);
      teardown.current = { invoke, key, timer: cleanup };
    };
  }, [ended, invoke, line_id, review_id]);

  async function reviewResponse() {
    if (ended || action.current || typeof view === "string" || view.state !== "reply_ready") return;
    const controller = new AbortController();
    action.current = controller;
    setReviewing(true);
    setError(undefined);
    try {
      const exact = await invoke<ReplyReview>(
        ops.review,
        { key: { line_id, review_id }, message: draft },
        controller.signal,
      );
      if (!controller.signal.aborted) setReview(exact);
    } catch (reason) {
      if (!controller.signal.aborted) setError(asError(reason));
    } finally {
      action.current = null;
      if (!controller.signal.aborted) setReviewing(false);
    }
  }

  async function speakResponse() {
    if (ended || !review || action.current || typeof view === "string" || view.state !== "reply_ready")
      return;
    polling.current?.abort();
    const controller = new AbortController();
    action.current = controller;
    setView("sending");
    setReview(undefined);
    setDraft("");
    setError(undefined);
    try {
      const result = await invoke<PhoneCall>(ops.answer, review, controller.signal);
      if (!controller.signal.aborted) {
        setView("sent");
        updated(result);
      }
    } catch (reason) {
      if (!controller.signal.aborted) {
        setView("closed");
        setError(asError(reason));
        void invoke(ops.close, { line_id, review_id }).catch(() => {});
      }
    } finally {
      action.current = null;
    }
  }

  const visibleView = ended && view !== "sent" ? "closed" : view;
  return (
    <section
      aria-label={t("Private phone conversation")}
      className="flex flex-col gap-3 rounded-md border border-line p-4"
    >
      <h3 className="font-medium">{t("Private phone conversation")}</h3>
      {visibleView === "loading" && <p role="status">{t("Checking the call")}</p>}
      {visibleView === "sent" && <p role="status">{t("Twilio accepted the response for this call.")}</p>}
      {visibleView === "closed" && <p role="status">{t("The private reply window has closed.")}</p>}
      {visibleView === "sending" && <p role="status">{t("Submitting the response to Twilio")}</p>}
      {!ended && error && <ErrorNote error={error} />}
      {typeof visibleView !== "string" && (
        <ConversationTurn
          view={visibleView}
          draft={draft}
          write={setDraft}
          review={review}
          reviewing={reviewing}
          edit={() => setReview(undefined)}
          reviewResponse={reviewResponse}
          speakResponse={speakResponse}
        />
      )}
      <Button kind="ghost" className="self-start" disabled={visibleView === "sending"} onClick={close}>
        {t("Close private reply")}
      </Button>
    </section>
  );
}

export function ConversationTurn({
  view,
  draft,
  write,
  review,
  reviewing,
  edit,
  reviewResponse,
  speakResponse,
}: {
  view: Status;
  draft: string;
  write: (draft: string) => void;
  review?: ReplyReview;
  reviewing: boolean;
  edit: () => void;
  reviewResponse: () => void;
  speakResponse: () => void;
}) {
  if (view.state === "waiting_for_consent")
    return <p role="status">{t("Waiting for the caller to opt in.")}</p>;
  if (view.state === "waiting_for_reply") return <p role="status">{t("Waiting for the caller’s reply.")}</p>;
  return (
    <>
      <div>
        <p className="text-sm font-medium">{t("Caller’s words as transcribed by Twilio")}</p>
        <blockquote
          className="border-l-2 border-line-strong pl-3 whitespace-pre-wrap wrap-anywhere"
          dir="auto"
        >
          {view.text}
        </blockquote>
      </div>
      {review ? (
        <div className="space-y-2">
          <p className="wrap-anywhere">
            {t("Response to {number} on call {call}", { number: review.recipient, call: review.call_id })}
          </p>
          <p>{review.language === "hindi" ? t("Hindi") : t("English")}</p>
          <blockquote className="border-l-2 border-line-strong pl-3 whitespace-pre-wrap wrap-anywhere">
            {review.request.message}
          </blockquote>
          <div className="flex flex-wrap gap-2">
            <Button kind="primary" onClick={speakResponse}>
              {t("Approve and speak this response")}
            </Button>
            <Button onClick={edit}>{t("Edit")}</Button>
          </div>
        </div>
      ) : (
        <>
          <Field
            label={t("Response to the caller")}
            hint={t("The caller waits briefly. Enter up to 300 characters.")}
          >
            <Input
              value={draft}
              maxLength={300}
              disabled={reviewing}
              onChange={(e) => write(e.target.value)}
            />
          </Field>
          <Button className="self-start" disabled={!draft.trim()} busy={reviewing} onClick={reviewResponse}>
            {t("Review exact response")}
          </Button>
        </>
      )}
    </>
  );
}
