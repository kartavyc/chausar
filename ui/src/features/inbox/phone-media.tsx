import { AudioLines } from "lucide-react";
import { useNarrow } from "@/shell/layout";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { PhoneMediaCall, PhoneMediaReview, PhoneMediaTurn, Phrase } from "@/contracts";
import { EngineError, asError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, IconButton, Load } from "@/kit";
import { useOwner } from "@/shell/role";

const ops = {
  available: "phone.media_available",
  review: "phone.media_review",
  start: "phone.media_start",
  turn: "phone.media_turn",
  stop: "phone.media_stop",
} as const;

type Stage =
  | { state: "idle" | "stopped" | "stopping" }
  | { state: "review"; review: PhoneMediaReview }
  | { state: "starting"; review: PhoneMediaReview; deadline: number }
  | { state: "active"; review: PhoneMediaReview; deadline: number; transcript: PhoneMediaTurn[] }
  | { state: "complete"; transcript: PhoneMediaTurn[] };

type Request = { controller: AbortController; stop?: { closeAfter: boolean } };

export function PhoneMediaEntry() {
  const { id } = useWorkspace();
  const owner = useOwner();
  const supported = useHasAll(Object.values(ops));
  return owner && supported ? <PhoneMediaControl key={id} /> : null;
}

function PhoneMediaControl() {
  const narrow = useNarrow();
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  return (
    <>
      {narrow ? (
        <IconButton icon={AudioLines} label={t("Two-way call test")} onClick={() => setOpen(true)} />
      ) : (
        <Button onClick={() => setOpen(true)}>{t("Two-way call test")}</Button>
      )}
      {open && <PhoneMediaDialog close={close} />}
    </>
  );
}

function PhoneMediaDialog({ close }: { close: () => void }) {
  const available = useOp(ops.available, {});
  const call = useCall();
  const bound = useRef<PhoneMediaCall | null>(null);
  const work = useRef<Request | null>(null);
  const [stage, setStage] = useState<Stage>({ state: "idle" });
  const [busy, setBusy] = useState(false);
  const [consent, setConsent] = useState(false);
  const [error, setError] = useState<EngineError>();

  const discard = useCallback(
    (target: PhoneMediaCall) => void call(ops.stop, target).catch(() => {}),
    [call],
  );
  useLayoutEffect(
    () => () => {
      work.current?.controller.abort();
      work.current = null;
      if (bound.current) discard(bound.current);
      bound.current = null;
    },
    [discard],
  );

  async function run<T>(
    request: (signal: AbortSignal) => Promise<T>,
    accept: (result: T) => void,
    discardResult?: (result: T) => void,
  ) {
    if (work.current) return;
    const pending = { controller: new AbortController() };
    work.current = pending;
    setBusy(true);
    setError(undefined);
    try {
      const result = await request(pending.controller.signal);
      if (work.current === pending) accept(result);
      else discardResult?.(result);
    } catch (reason) {
      if (work.current === pending) setError(asError(reason));
    } finally {
      if (work.current === pending) {
        work.current = null;
        setBusy(false);
      }
    }
  }

  const stop = useCallback(
    async (closeAfter = false) => {
      if (work.current?.stop) {
        if (closeAfter) work.current.stop.closeAfter = true;
        return;
      }
      work.current?.controller.abort();
      work.current = null;
      const target = bound.current;
      if (!target) {
        if (closeAfter) close();
        return;
      }
      const pending = { controller: new AbortController(), stop: { closeAfter } };
      work.current = pending;
      setBusy(true);
      setConsent(false);
      setError(undefined);
      setStage({ state: "stopping" });
      try {
        await call(ops.stop, target, pending.controller.signal);
      } catch (reason) {
        if (work.current !== pending) return;
        const failure = asError(reason);
        // A stale call key means this dialog's grant is already gone.
        if (failure.code !== "conflict") {
          work.current = null;
          setBusy(false);
          setError(failure);
          return;
        }
      }
      if (work.current !== pending) return;
      work.current = null;
      bound.current = null;
      setBusy(false);
      setStage({ state: "stopped" });
      if (pending.stop.closeAfter) close();
    },
    [call, close],
  );

  const deadline = stage.state === "starting" || stage.state === "active" ? stage.deadline : null;
  useLayoutEffect(() => {
    if (deadline === null) return;
    const timer = setTimeout(() => void stop(), Math.max(0, deadline - performance.now()));
    return () => clearTimeout(timer);
  }, [deadline, stop]);

  function reviewCall() {
    void run(
      async () => {
        setConsent(false);
        setStage({ state: "idle" });
        // Only the reply has the call ID. Keep listening so a closed dialog can release its review.
        const review = await call(ops.review, { transport: "loopback" });
        if (review.call.transport !== "loopback") {
          throw new EngineError({
            code: "unavailable",
            message: t("Two-way phone audio is unavailable on this engine."),
          });
        }
        return review;
      },
      (review) => {
        bound.current = review.call;
        setStage({ state: "review", review });
      },
      (review) => discard(review.call),
    );
  }

  function startCall(review: PhoneMediaReview, approvedAt: number) {
    if (!consent) return;
    const deadline = approvedAt + review.duration_ms;
    void run(
      (signal) => {
        setStage({ state: "starting", review, deadline });
        return call(ops.start, { call: review.call, consent }, signal);
      },
      () => {
        if (performance.now() >= deadline) void stop();
        else setStage({ state: "active", review, deadline, transcript: [] });
      },
    );
  }

  function nextExchange(active: Extract<Stage, { state: "active" }>) {
    if (error) return;
    if (performance.now() >= active.deadline) {
      void stop();
      return;
    }
    const sequence = active.transcript.length + 1;
    void run(
      (signal) => call(ops.turn, { call: active.review.call, sequence }, signal),
      (exchange) => {
        if (performance.now() >= active.deadline) {
          void stop();
          return;
        }
        const transcript = [...active.transcript, exchange];
        if (exchange.active) {
          setStage({ ...active, transcript });
        } else {
          bound.current = null;
          setStage({ state: "complete", transcript });
        }
      },
    );
  }

  return (
    <Dialog title={t("Two-way call test")} open onOpenChange={(open) => !open && void stop(true)}>
      <Load query={available}>
        {(supported) =>
          supported === true ? (
            <div className="flex flex-col gap-3">
              <p className="text-sm text-mute">
                {t("This local test uses generated audio and fictional phone numbers.")}
              </p>
              {error && <ErrorNote error={error} />}
              {stage.state === "stopped" && (
                <p role="status">{t("Test call stopped. Transcript cleared.")}</p>
              )}
              {stage.state === "stopping" && (
                <>
                  <p role="status">{busy ? t("Stopping test call") : t("Stop could not be confirmed")}</p>
                  <Button kind="danger" busy={busy} onClick={() => void stop()}>
                    {t("Stop")}
                  </Button>
                </>
              )}
              {(stage.state === "idle" || stage.state === "stopped" || stage.state === "complete") && (
                <Button busy={busy} onClick={reviewCall}>
                  {t("Review test call")}
                </Button>
              )}
              {(stage.state === "review" || stage.state === "starting") && (
                <>
                  <p className="nums">
                    {t("From {from} to {to}", { from: stage.review.from, to: stage.review.to })}
                  </p>
                  <p>
                    {t("One call lasts up to {seconds} seconds and {exchanges} audio exchanges.", {
                      seconds: stage.review.duration_ms / 1000,
                      exchanges: stage.review.exchanges,
                    })}
                  </p>
                  <p>
                    {t(
                      "The private transcript stays in this panel. Stopping or closing the panel clears it.",
                    )}
                  </p>
                  <Checkbox
                    checked={consent}
                    onChange={setConsent}
                    disabled={stage.state === "starting"}
                    label={t("I agree to two-way test audio and a private transcript for this call.")}
                  />
                  <div className="flex flex-wrap gap-2">
                    <Button
                      kind="primary"
                      disabled={!consent || stage.state === "starting"}
                      busy={busy}
                      onClick={() => startCall(stage.review, performance.now())}
                    >
                      {t("Approve and start test call")}
                    </Button>
                    <Button onClick={() => void stop()}>{t("Cancel")}</Button>
                  </div>
                </>
              )}
              {stage.state === "active" && (
                <>
                  {!error && (
                    <p className="font-semibold" role="status">
                      {t("Test call active")}
                    </p>
                  )}
                  <div className="flex flex-wrap gap-2">
                    <Button busy={busy} disabled={!!error} onClick={() => nextExchange(stage)}>
                      {t("Exchange audio")}
                    </Button>
                    <Button kind="danger" onClick={() => void stop()}>
                      {t("Stop")}
                    </Button>
                  </div>
                </>
              )}
              {stage.state === "complete" && <p role="status">{t("Test call ended")}</p>}
              {!error &&
                (stage.state === "active" || stage.state === "complete") &&
                stage.transcript.length > 0 && (
                  <section aria-label={t("Private test transcript")}>
                    <h3 className="font-medium">{t("Private test transcript")}</h3>
                    <ol className="space-y-2" aria-live="polite">
                      {stage.transcript.map(({ sequence, caller, assistant }) => (
                        <li key={sequence}>
                          <p>
                            {t("Test caller")} · {phrase(caller)}
                          </p>
                          <p>
                            {t("Test assistant")} · {phrase(assistant)}
                          </p>
                        </li>
                      ))}
                    </ol>
                  </section>
                )}
            </div>
          ) : (
            <p>{t("Two-way phone audio is unavailable on this engine.")}</p>
          )
        }
      </Load>
    </Dialog>
  );
}

function phrase(value: Phrase): string {
  switch (value) {
    case "ask_about_repair":
      return t("When can you look at the repair?");
    case "offer_repair_time":
      return t("We have a time tomorrow at ten.");
    case "accept_repair_time":
      return t("Tomorrow at ten works for me.");
    case "confirm_repair_time":
      return t("I’ll see you tomorrow at ten.");
  }
}
