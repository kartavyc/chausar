/** A call belongs to one visible studio and one chat, never to the route behind it. */
import { type RefObject, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Agent, Choice, VoiceStatus } from "@/contracts";
import { asError, EngineError, useCall, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import type { DraftStore } from "./drafts";
import { useStartChat } from "./send";
import { VoiceSegments, type VoiceClip } from "./voice-sharing";
import { liveTurn } from "./voice-stream";
import { inputError, quietInput, useVoiceInput } from "./voice-input";
import { useVoicePlayback } from "./voice-playback";
import { completeSentence, handsFreeTurn } from "./voice-turn";
import { base64, Ear, micProblem, listenIn, timings, useLatest } from "./voice";

export type VoiceTarget = {
  home?: { agent: string };
  conversationId?: string;
  recipients: Agent[];
  choice?: Choice | null;
  source: DraftStore;
  incoming?: { agentId: string; openChat: () => void };
};

type Capture = "typing" | "ready" | "starting" | "listening" | "hearing" | "muted" | "idle";

export function useVoiceCall(
  target: VoiceTarget,
  live: boolean,
  nameFirst: boolean,
  liveVoices?: readonly string[],
) {
  const [partial, caption] = useState("");
  const call = useCall();
  const startChat = useStartChat();
  const online = useStatus().state === "online";
  const [room, setRoom] = useState(target.conversationId);
  const roomRef = useRef(room);
  const [after, setAfter] = useState<number | null>(target.conversationId ? null : 0);
  const [capture, setCapture] = useState<Capture>("ready");
  const [writing, write] = useState(0);
  const [waiting, wait] = useState(false);
  const [blocked, setBlocked] = useState(false);
  const [error, fail] = useState("");
  const [unspoken, notice] = useState("");
  const inputSettings = useVoiceInput();
  const { change } = inputSettings;
  // Name first lasts for this call. Keep the device's push-to-talk choice intact.
  const settings = nameFirst ? { ...inputSettings.settings, hold: false } : inputSettings.settings;
  const { speed, hold } = settings;
  const [levels, level] = useState<number[]>([]);
  const ear = useRef<Ear | null>(null);
  const incoming = useRef(Promise.resolve());
  const startTime = useRef(0);
  const pending = useRef("");
  const segments = useRef<VoiceSegments | undefined>(undefined);
  const held = useRef<ReturnType<typeof setTimeout> | null>(null);
  const token = useRef<AbortController | null>(null);
  const messages = useOp(
    "messages.list",
    { conversation_id: room ?? "", limit: 64 },
    {
      enabled: !!room && after !== null && capture !== "ready",
      topics: ["messages", "runs"],
      every: 1600,
    },
  );
  const lines = useMemo(
    () => (messages.data ?? []).filter((m) => m.seq > (after ?? Infinity)).reverse(),
    [messages.data, after],
  );
  const playback = useVoicePlayback({
    lines,
    ear,
    live,
    liveVoices,
    speed,
    startTime,
    wait,
    notice,
    enabled:
      online &&
      !!room &&
      after !== null &&
      !writing &&
      capture !== "ready" &&
      capture !== "starting" &&
      capture !== "hearing" &&
      !(hold && capture === "listening") &&
      !(live && capture === "muted"),
  });
  const { reading, interrupt, finish, resume } = playback;
  const checkIncoming = async (signal: AbortSignal) => {
    const incoming = target.incoming;
    if (!incoming) return;
    const [agent, chat] = await Promise.all([
      call("agents.get", { id: incoming.agentId }, signal),
      call("conversations.get", { id: target.conversationId ?? "" }, signal),
    ]);
    signal.throwIfAborted();
    if (
      agent.state !== "active" ||
      agent.hidden ||
      chat.state !== "open" ||
      chat.kind !== "direct" ||
      chat.agent_ids.length !== 1 ||
      chat.agent_ids[0] !== incoming.agentId
    )
      throw new EngineError({ code: "conflict", message: t("The agent or chat is no longer available.") });
  };
  const saveForReview = (text: string, uncertain = false) => {
    target.source.set((d) => ({
      ...d,
      saved: [{ id: crypto.randomUUID(), text, files: [], home: target.home, uncertain }, ...d.saved],
    }));
  };
  const preserve = (words: string) => {
    if (words) target.source.set((d) => ({ ...d, text: [d.text, words].filter(Boolean).join("\n\n") }));
  };
  const flush = () => {
    if (held.current) clearTimeout(held.current);
    segments.current = undefined;
    preserve(pending.current);
    pending.current = "";
  };
  const mute = () => {
    playback.cancelResume();
    token.current?.abort();
    token.current = null;
    ear.current?.stop();
    ear.current = null;
    flush();
    level([]);
    caption("");
    setCapture("muted");
  };
  const stop = () => {
    mute();
    void finish();
  };
  const suspend = () => {
    if (capture === "ready") return;
    playback.setReadBack(false);
    if (capture === "typing") {
      void finish();
      return;
    }
    stop();
  };
  const latest = useLatest({ stop, suspend });
  useLayoutEffect(() => {
    const close = () => latest.current.stop();
    const hidden = () => {
      if (document.hidden) latest.current.suspend();
    };
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("pagehide", close);
    return () => {
      window.removeEventListener("pagehide", close);
      document.removeEventListener("visibilitychange", hidden);
      close();
    };
  }, [latest]);
  useEffect(() => {
    if (!online && (ear.current || reading || token.current)) {
      latest.current.suspend();
    }
  }, [latest, online, reading]);

  // Releasing the control closes the microphone straight away. Only a deliberate
  // release over the same control can leave a transcription in flight.
  const release = (send: boolean) => {
    const input = ear.current;
    if (!input || !hold) return;
    if (!send || !input.hearing) {
      mute();
      notice(
        send
          ? t("No speech detected. Hold until you’ve finished speaking.")
          : t("Turn cancelled. Nothing sent."),
      );
      return;
    }
    input.cut();
    input.stop();
    ear.current = null;
    level([]);
    setCapture("idle");
  };
  const deliver = async (
    words: string,
    endedAt: number,
    ctl: AbortController,
    addressed?: { id: string; name: string },
    voice?: () => VoiceClip | undefined,
    spoken = true,
  ) => {
    ctl.signal.throwIfAborted();
    await finish();
    ctl.signal.throwIfAborted();
    wait(true);
    startTime.current = endedAt;
    const id = roomRef.current;
    try {
      if (target.incoming) await checkIncoming(ctl.signal);
      const agent = addressed?.id ?? (!id ? target.home?.agent : undefined);
      if (agent !== undefined) {
        const active = await call("agents.get", { id: agent }, ctl.signal);
        ctl.signal.throwIfAborted();
        if (
          active.id !== agent ||
          active.state !== "active" ||
          active.hidden ||
          (target.home && target.home.agent !== agent) ||
          (addressed && active.name !== addressed.name) ||
          (!id && (target.recipients.length !== 1 || target.recipients[0]?.id !== agent))
        )
          throw new EngineError({
            code: "conflict",
            message: t("This agent is unavailable. Close Voice mode and choose another agent."),
          });
      }
      // Consent can change while playback finishes or the incoming chat is checked.
      ctl.signal.throwIfAborted();
      const clip = id && voice?.();
      if (id && clip) {
        await call("voice.send_message", { conversation_id: id, text: words, ...clip });
      } else if (id) {
        const incomingAgent = target.incoming?.agentId;
        await call("messages.send", {
          conversation_id: id,
          text: words,
          expected_agents: incomingAgent ? [incomingAgent] : undefined,
          to: incomingAgent ? [incomingAgent] : addressed ? [addressed.id] : undefined,
          ...(spoken && { spoken }),
        });
      } else {
        await startChat(
          {
            text: words,
            files: [],
            to: addressed ? [addressed.id] : [],
            choice: target.choice ?? undefined,
            spoken,
          },
          target.recipients.map((a) => a.id),
          {
            signal: ctl.signal,
            voice,
            opened: (c) => {
              roomRef.current = c.id;
              setRoom(c.id);
            },
          },
        );
      }
    } catch (e) {
      wait(false);
      throw e;
    }
  };
  const keyboard = () => {
    stop();
    setBlocked(false);
    fail("");
    notice("");
    token.current = new AbortController();
    setCapture("typing");
  };
  const typeTurn = async (words: string) => {
    const ctl = token.current;
    if (!ctl || capture !== "typing" || !online)
      throw new Error(t("Connection lost. Your microphone is off."));
    // Do not play old history or replies received while the person
    // was still deciding what to send in an existing chat.
    if (after === null && roomRef.current) {
      const recent = await call("messages.list", { conversation_id: roomRef.current, limit: 1 }, ctl.signal);
      ctl.signal.throwIfAborted();
      setAfter(recent[0]?.seq ?? 0);
    }
    await deliver(words, performance.now(), ctl, undefined, undefined, false);
  };
  const begin = async (
    consent: VoiceStatus,
    privateMode: boolean,
    permission?: RefObject<VoiceClip["recipient"] | undefined>,
  ) => {
    const recipient = permission?.current;
    if (ear.current || !online || (hold && writing)) return;
    if (hold) interrupt();
    const named = !hold && nameFirst;
    const ctl = new AbortController();
    token.current = ctl;
    const e = new Ear();
    ear.current = e;
    e.playing = playback.isReading;
    const active = () => token.current === ctl && !ctl.signal.aborted;
    e.pause = hold ? Infinity : settings.pause;
    if (hold)
      e.onLimit = () => {
        if (!active()) return;
        mute();
        fail(t("Two-minute limit reached. Nothing sent. Try a shorter turn."));
      };
    setCapture("starting");
    setBlocked(false);
    fail("");
    notice("");
    level([]);
    const language = listenIn(inputSettings.language);
    let quietSince = 0;
    let warned = false;
    e.onLevel = (v) => {
      if (!active()) return;
      if (v < 0.0001) {
        if (!quietSince) quietSince = performance.now();
        if (!warned && performance.now() - quietSince >= 8000) {
          notice(quietInput(e.inputLabel));
          warned = true;
        }
      } else {
        if (warned) notice("");
        quietSince = 0;
        warned = false;
      }
      level((previous) =>
        v === 0 && previous.length === 48 && previous.every((n) => n === 0)
          ? previous
          : [...previous.slice(-47), v],
      );
    };
    e.onEnded = () => {
      if (active()) {
        mute();
        fail(t("Microphone disconnected. Choose another input and try again."));
      }
    };
    let turn: ReturnType<typeof liveTurn> | undefined;
    // In hold mode even paid live transcription waits for release. These
    // samples reference the same frames as Ear, never a second recording.
    const clips: Float32Array[] = [];
    if (live) e.onSpeech = (x) => (hold ? clips.push(x) : turn?.push(x));
    const openStream = () => {
      caption("");
      const stream = liveTurn(call, ctl.signal, (part) => {
        if (active() && turn === stream && !named) caption(part.transcript);
      });
      turn = stream;
      void stream.result.catch(() => {
        if (!active()) return;
        mute();
        fail(t("Live audio stopped. Try the local voice."));
      });
    };
    let cutIn: string | null = null;
    e.onStart = () => {
      if (!active()) return;
      cutIn = playback.cutIn();
      if (held.current) clearTimeout(held.current);
      setCapture("hearing");
      if (live && !hold) openStream();
    };
    e.onUtterance = (blob, endedAt) => {
      if (!active()) return;
      if (live && hold) {
        openStream();
        for (const sample of clips) turn?.push(sample);
        clips.length = 0;
      }
      const pausedHere = cutIn;
      const opened = turn;
      if (opened) opened.finish();
      setCapture("listening");
      write((n) => n + 1);
      // A slow sentence cannot arrive after a faster one. End and Mute fence
      // pending requests. Words already transcribed go back to the original draft.
      incoming.current = incoming.current
        .then(async () => {
          if (!active()) return;
          const hear = async () => {
            if (opened) return opened.result;
            if (live) return "";
            const audio = await base64(blob);
            if (!active()) return "";
            const result = await call(privateMode ? "voice.hear_local" : "voice.hear", {
              audio,
              language,
              expected_listen: consent.listen,
              expected_keep: consent.keep,
            });
            return result.text.trim();
          };
          const text = await hear();
          if (active() && turn === opened) caption("");
          timings.heard.push(Math.round(performance.now() - endedAt));
          const turnInput = hold
            ? { kind: "message" as const, text, to: undefined }
            : handsFreeTurn(text, named ? target.recipients : undefined, pausedHere ?? undefined);
          // Never put side conversations, controls or a late name-gated
          // transcript into the regular composer after the microphone closed.
          if (!active()) {
            if (!named && turnInput.kind === "message") preserve(text);
            return;
          }
          if (turnInput.kind !== "message") {
            flush();
            if (turnInput.kind === "mute") {
              mute();
              notice("");
            } else if (turnInput.kind === "resume") {
              if (!resume()) notice(t("No paused reply to resume."));
            } else if (turnInput.kind === "pause") {
              interrupt();
              notice("");
            } else if (turnInput.kind === "echo") {
              notice(t("I heard the reply through the microphone. Try headphones or lower the volume."));
            } else {
              // Recover from noise locally. Never start a second paid read automatically.
              if (pausedHere !== null && !live) resume();
              notice(
                turnInput.kind === "incomplete"
                  ? t("Nothing sent. Repeat the name and a complete sentence.")
                  : named
                    ? t("Nothing sent. Start with “Hey” and one agent’s full name.")
                    : t("No speech detected. Try again."),
              );
            }
            return;
          }
          if (!text.trim()) {
            // A held turn already passed the sound gate. The microphone worked.
            notice(t("I heard sound but couldn’t make out any words. Nothing sent. Try speaking again."));
            return;
          }
          notice("");
          if (recipient && permission?.current === recipient)
            (segments.current ??= new VoiceSegments()).add(blob);
          pending.current = [pending.current, text].filter(Boolean).join(" ");
          if (held.current) clearTimeout(held.current);
          if (!hold && !completeSentence(pending.current)) {
            held.current = setTimeout(() => {
              if (!active() || e.hearing) return;
              flush();
              notice(t("I saved an unfinished sentence in your draft."));
            }, 2500);
            return;
          }
          const words = pending.current;
          const audio = segments.current;
          pending.current = "";
          segments.current = undefined;
          try {
            const clip = recipient && (await audio?.finish(recipient));
            if (recipient && !clip && permission?.current === recipient)
              notice(t("Long message. Only the transcript will be sent."));
            await deliver(
              words,
              endedAt,
              ctl,
              turnInput.to,
              clip ? () => (permission?.current === recipient ? clip : undefined) : undefined,
            );
          } catch (err) {
            const uncertain = asError(err).code === "uncertain";
            if (named || uncertain) {
              saveForReview(words, uncertain);
              notice(t("Check Saved drafts before trying again."));
            } else preserve(words);
            throw err;
          }
        })
        .catch((err) => {
          if (!active()) return;
          mute();
          fail(asError(err).message);
        })
        .finally(() => write((n) => n - 1));
    };
    let startingMic = false;
    try {
      if (target.incoming) await checkIncoming(ctl.signal);
      if (after === null && roomRef.current) {
        const before = await call(
          "messages.list",
          { conversation_id: roomRef.current, limit: 1 },
          ctl.signal,
        );
        if (!active()) return;
        setAfter(before[0]?.seq ?? 0);
      }
      if (!active()) return;
      startingMic = true;
      await e.start(settings.deviceId);
      if (!active()) return e.stop();
      setCapture("listening");
    } catch (err) {
      if (!active()) return;
      mute();
      setBlocked(startingMic && micProblem(err) === "blocked");
      fail(startingMic ? inputError(err, settings.deviceId) : asError(err).message);
    }
  };

  const speaking = reading?.started;
  const state =
    capture === "typing"
      ? speaking
        ? t("Speaking")
        : t("Type and listen")
      : capture === "ready"
        ? t("Ready to talk")
        : capture === "starting"
          ? t("Starting microphone")
          : speaking
            ? t("Speaking")
            : capture === "muted"
              ? t("Microphone off")
              : capture === "hearing"
                ? t("Hearing you")
                : writing
                  ? t("Writing it down")
                  : waiting || reading || lines.at(-1)?.state === "writing"
                    ? t("Thinking")
                    : capture === "idle"
                      ? t("Ready to talk")
                      : nameFirst
                        ? t("Listening for a name")
                        : t("Listening");
  return {
    room,
    keyboard,
    typeTurn,
    lines,
    partial,
    reset: () => {
      stop();
      setCapture("ready");
      setBlocked(false);
      fail("");
      notice("");
    },
    capture,
    state,
    levels,
    blocked,
    error: error || messages.error?.message,
    unspoken,
    speed,
    setSpeed: (speed: number) => change({ speed }),
    ...inputSettings,
    settings,
    release,
    writing,
    speaking,
    online,
    nameFirst,
    ...playback,
    begin,
    mute,
    stop,
  };
}
