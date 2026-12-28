import { AudioLines } from "lucide-react";
import { useNarrow } from "@/shell/layout";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  type EngineError,
  type OpName,
  asError,
  useCall,
  useOp,
  useOperations,
  useWorkspace,
} from "@/engine";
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

type Call = { transport: "loopback"; line_id: string; call_id: string };
type Review = { call: Call; from: string; to: string; duration_ms: number; exchanges: number };
type Phrase = "ask_about_repair" | "offer_repair_time" | "accept_repair_time" | "confirm_repair_time";
type Exchange = { sequence: number; caller: Phrase; assistant: Phrase; active: boolean };
type Stage =
  | { state: "idle" | "stopped" | "stopping" }
  | { state: "review"; review: Review }
  | { state: "active"; review: Review; deadline: number; transcript: Exchange[] }
  | { state: "complete"; transcript: Exchange[] };

export function PhoneMediaEntry() {
  const narrow = useNarrow();
  const [open, setOpen] = useState(false);
  const { id } = useWorkspace();
  const owner = useOwner();
  const { data } = useOperations();
  if (!owner || !Object.values(ops).every((op) => data?.has(op))) return null;
  return (
    <>
      {narrow ? (
        <IconButton icon={AudioLines} label={t("Two-way call test")} onClick={() => setOpen(true)} />
      ) : (
        <Button onClick={() => setOpen(true)}>{t("Two-way call test")}</Button>
      )}
      {open && <PhoneMediaDialog key={id} close={() => setOpen(false)} />}
    </>
  );
}

function PhoneMediaDialog({ close }: { close: () => void }) {
  const available = useOp(ops.available as OpName, {});
  const call = useCall();
  // These operations are typed locally until the shared contracts are regenerated.
  const invoke = useCallback(
    <T,>(op: (typeof ops)[keyof typeof ops], input: object, signal?: AbortSignal) =>
      call(op as OpName, input as never, signal) as Promise<T>,
    [call],
  );
  const bound = useRef<Call | null>(null);
  const work = useRef<AbortController | null>(null);
  const [stage, setStage] = useState<Stage>({ state: "idle" });
  const [busy, setBusy] = useState(false);
  const [consent, setConsent] = useState(false);
  const [error, setError] = useState<EngineError>();

  useEffect(
    () => () => {
      work.current?.abort();
      work.current = null;
      if (bound.current) void invoke(ops.stop, bound.current).catch(() => {});
      bound.current = null;
    },
    [invoke],
  );

  async function run<T>(op: (typeof ops)[keyof typeof ops], input: object, accept: (result: T) => void) {
    if (work.current) return;
    const controller = new AbortController();
    work.current = controller;
    setBusy(true);
    setError(undefined);
    try {
      const result = await invoke<T>(op, input, controller.signal);
      if (work.current === controller) accept(result);
    } catch (reason) {
      if (work.current === controller) setError(asError(reason));
    } finally {
      if (work.current === controller) {
        work.current = null;
        setBusy(false);
      }
    }
  }

  const stop = useCallback(
    async (closeAfter = false) => {
      work.current?.abort();
      const target = bound.current;
      if (!target) {
        if (closeAfter) close();
        return;
      }
      const controller = new AbortController();
      work.current = controller;
      setBusy(true);
      setConsent(false);
      setError(undefined);
      setStage({ state: "stopping" });
      try {
        await invoke(ops.stop, target, controller.signal);
      } catch (reason) {
        if (work.current !== controller) return;
        const failure = asError(reason);
        // A stale call key means this dialog's grant is already gone.
        if (failure.code !== "conflict") {
          work.current = null;
          setBusy(false);
          setError(failure);
          return;
        }
      }
      if (work.current !== controller) return;
      work.current = null;
      bound.current = null;
      setBusy(false);
      setStage({ state: "stopped" });
      if (closeAfter) close();
    },
    [close, invoke],
  );

  const deadline = stage.state === "active" ? stage.deadline : null;
  useEffect(() => {
    if (deadline === null) return;
    const timer = setTimeout(() => void stop(), Math.max(0, deadline - performance.now()));
    return () => clearTimeout(timer);
  }, [deadline, stop]);

  function reviewCall() {
    setConsent(false);
    setStage({ state: "idle" });
    void run<Review>(ops.review, { transport: "loopback" }, (review) => {
      bound.current = review.call;
      setStage({ state: "review", review });
    });
  }

  function startCall(review: Review, approvedAt: number) {
    const deadline = approvedAt + review.duration_ms;
    void run(ops.start, { call: review.call, consent }, () => {
      setStage({ state: "active", review, deadline, transcript: [] });
    });
  }

  function nextExchange(active: Extract<Stage, { state: "active" }>) {
    const sequence = active.transcript.length + 1;
    void run<Exchange>(ops.turn, { call: active.review.call, sequence }, (exchange) => {
      const transcript = [...active.transcript, exchange];
      if (exchange.active) {
        setStage({ ...active, transcript });
      } else {
        bound.current = null;
        setStage({ state: "complete", transcript });
      }
    });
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
              {stage.state === "review" && (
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
                    disabled={busy}
                    label={t("I agree to two-way test audio and a private transcript for this call.")}
                  />
                  <div className="flex flex-wrap gap-2">
                    <Button
                      kind="primary"
                      disabled={!consent}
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
                  <p className="font-semibold" role="status">
                    {t("Test call active")}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    <Button busy={busy} onClick={() => nextExchange(stage)}>
                      {t("Exchange audio")}
                    </Button>
                    <Button kind="danger" onClick={() => void stop()}>
                      {t("Stop")}
                    </Button>
                  </div>
                </>
              )}
              {stage.state === "complete" && <p role="status">{t("Test call ended")}</p>}
              {(stage.state === "active" || stage.state === "complete") && stage.transcript.length > 0 && (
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
