import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Send, Square, Volume2 } from "lucide-react";
import { type EngineError, asError, useAction, useOp, useWorkspace } from "@/engine";
import { useMay } from "@/shell/role";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Keys, Textarea, prefs, useStore } from "@/kit";
import { useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { type VoiceTarget } from "./voice-call";
import { languageOf, speak, stopSpeaking, voiceFor } from "./voice";
import { useVoiceChoice } from "./voice-choices";
import { useNarrow } from "@/shell/layout";
import { sendKey } from "./composer-keys";
import { removeSaved } from "./drafts";

/** A sample uses an installed voice only. Stopping or leaving interrupts
 * the current sample even if the platform does not fire onend. */
export function VoiceSample({ target, speed }: { target: VoiceTarget; speed: number }) {
  const voices = useVoiceChoice();
  const [playing, set] = useState(false);
  const [failed, fail] = useState(false);
  const active = useRef<symbol | null>(null);
  const text = t("Here’s how a reply will sound.");
  const first = target.recipients[0];
  const voice = (first && voices.local(first.id)) ?? voiceFor(languageOf(text));
  const stop = () => {
    if (active.current) {
      active.current = null;
      stopSpeaking();
    }
  };
  useLayoutEffect(() => {
    const hide = () => {
      if (document.hidden) {
        stop();
        set(false);
      }
    };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      stop();
    };
  }, []);
  if (!voice?.localService) return null;
  return (
    <>
      <Button
        kind="ghost"
        size="sm"
        icon={playing ? Square : Volume2}
        aria-pressed={playing}
        onClick={() => {
          if (playing) {
            stop();
            set(false);
            return;
          }
          const sample = Symbol();
          active.current = sample;
          set(true);
          fail(false);
          const finish = (all: boolean) => {
            if (active.current !== sample) return;
            active.current = null;
            set(false);
            fail(!all);
          };
          void speak("voice-sample", text, { voice, rate: speed }).then(
            (result) => finish(result.all),
            () => finish(false),
          );
        }}
      >
        {playing ? t("Stop sample") : t("Preview device voice")}
      </Button>
      {failed && (
        <span className="text-sm text-fail" role="alert">
          {t("Could not play the sample on this device.")}
        </span>
      )}
    </>
  );
}

/** Playback and agent work are separate. A delayed Stop can only stop
 * the one run displayed, never a replacement or another agent's group. */
export function VoiceWork({ room, online }: { room: string; online: boolean }) {
  const ws = useWorkspace();
  const { byId } = useAgents();
  const mayStop = useMay("runs.stop");
  const chat = useOp(
    "conversations.get",
    { id: room },
    { topics: ["runs", "messages", "queued_messages"], every: 2300 },
  );
  const stop = useAction("runs.stop", { quiet: true });
  const c = chat.data;
  const job = c?.active.length === 1 ? c.active[0] : undefined;
  const detail = useOp(
    "runs.get",
    { id: job?.id ?? "" },
    { enabled: job?.state === "waiting", topics: ["runs"] },
  );
  const approval = detail.data?.id === job?.id && detail.data?.waiting.some((w) => w.kind === "approval");
  const reset = stop.reset;
  useEffect(() => {
    if (stop.isSuccess && c?.active.some((j) => !stop.variables.expected_run_ids?.includes(j.id))) reset();
  }, [stop.isSuccess, c, stop.variables, reset]);
  if (chat.error || !c || c.workspace_id !== ws.id || c.id !== room) return null;
  const who = job ? agentName(byId.get(job.agent_id)) : "";
  const waiting = job?.state === "waiting" || job?.state === "blocked";
  const summary = job
    ? waiting
      ? approval
        ? t("{name} needs approval. Check the chat.", { name: who })
        : t("{name} is waiting. Check the chat.", { name: who })
      : job.state === "queued"
        ? t("{name} is next", { name: who })
        : t("{name} is working", { name: who })
    : c.active.length
      ? t("Several agents are working. Manage them in chat.")
      : "";
  if (!summary && !c.queued && !stop.error && !stop.data) return null;
  return (
    <div className="mx-3 my-3 space-y-2 text-sm text-fg2 narrow:mx-0">
      {stop.error && <ErrorNote error={stop.error} />}
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line bg-surface px-3 py-2">
        <div className="min-w-0 flex-1 break-words" aria-live="polite">
          {summary && <p className="font-medium text-fg">{summary}</p>}
          {!summary && stop.data && <p>{t("Work stopped")}</p>}
          {c.queued > 0 && <p>{tn(c.queued, "1 message waiting", "{n} messages waiting")}</p>}
          {!!c.active.length && <p className="text-xs">{t("Ending voice mode leaves work running.")}</p>}
        </div>
        {job && mayStop && online && (
          <Button
            size="sm"
            icon={Square}
            busy={stop.isPending}
            onClick={() =>
              stop.mutate(
                { conversation_id: room, expected_run_ids: [job.id] },
                {
                  onSettled: () => {
                    void chat.refetch();
                  },
                },
              )
            }
          >
            {t("Stop work")}
          </Button>
        )}
      </div>
    </div>
  );
}

/** Only these words travel. Unsent drafts never get combined with the
 * regular composer or its attachments. Recovery stays in its scoped store. */
export function TypedTurn({
  target,
  send,
  online,
}: {
  target: VoiceTarget;
  send: (words: string) => Promise<void>;
  online: boolean;
}) {
  const { source, home } = target;
  const may = useMay("messages.send");
  const [text, set] = useState("");
  const words = useRef("");
  const [busy, sending] = useState(false);
  const lock = useRef(false);
  const [error, failed] = useState<EngineError>();
  const input = useRef<HTMLTextAreaElement>(null);
  const hint = useId();
  const narrow = useNarrow() && window.__CHAUSAR__?.platform !== "desktop";
  const enterSends = useStore(prefs, (p) => p.enterSends) && !narrow;
  useLayoutEffect(() => {
    input.current?.focus();
    const leave = () => {
      const text = words.current;
      words.current = "";
      if (!text.trim()) return;
      source.set((d) => ({ ...d, saved: [{ text, id: crypto.randomUUID(), files: [], home }, ...d.saved] }));
    };
    const hidden = (e: PageTransitionEvent) => {
      if (!e.persisted) leave();
    };
    window.addEventListener("pagehide", hidden);
    return () => {
      window.removeEventListener("pagehide", hidden);
      leave();
    };
  }, [source, home]);
  const submit = async () => {
    const draft = words.current;
    const text = draft.trim();
    if (!may || !online || !text || lock.current || document.hidden) return;
    lock.current = true;
    words.current = "";
    sending(true);
    failed(undefined);
    // Park independently until acknowledged, including when the dialog is
    // closed during a send. Never silently retry an uncertain delivery.
    const id = crypto.randomUUID();
    source.set((d) => ({ ...d, saved: [{ id, text: draft, files: [], home, uncertain: true }, ...d.saved] }));
    try {
      await send(text);
      removeSaved(source, id);
      set("");
    } catch (e) {
      const problem = asError(e);
      if (problem.code !== "uncertain" && input.current) {
        removeSaved(source, id);
        words.current = draft;
      } else set("");
      failed(problem);
    } finally {
      lock.current = false;
      sending(false);
      input.current?.focus();
    }
  };
  return (
    <div className="space-y-2">
      {error && <ErrorNote error={error} />}
      <div className="flex items-end gap-2">
        <Textarea
          className="min-w-0 flex-1"
          ref={input}
          aria-label={t("Type a message")}
          rows={1}
          maxRows={3}
          value={text}
          readOnly={busy || !may}
          aria-describedby={hint}
          placeholder={t("Type a message")}
          onChange={(e) => {
            words.current = e.target.value;
            set(words.current);
            failed(undefined);
          }}
          onKeyDown={(e) => {
            const action = sendKey(e.nativeEvent, enterSends);
            if (!action) return;
            e.preventDefault();
            if (action !== "ignore") void submit();
          }}
        />
        <Button
          icon={Send}
          kind="primary"
          busy={busy}
          disabled={!may || !text.trim() || !online}
          onClick={() => void submit()}
        >
          {t("Send")}
        </Button>
      </div>
      <p id={hint} className="text-xs text-fg2">
        <Keys combo={enterSends ? "enter" : "mod+enter"} /> {t("sends")} ·{" "}
        {t("Unsent words go to Saved drafts when you leave.")}
      </p>
    </div>
  );
}
