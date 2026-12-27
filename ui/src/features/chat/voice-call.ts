/** A call belongs to one visible studio and one chat, never to the route behind it. */
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Agent, Choice, Message, VoiceStatus } from "@/contracts";
import { asError, EngineError, useCall, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import type { DraftStore } from "./drafts";
import { useStartChat } from "./send";
import { liveTurn, readLive } from "./voice-stream";
import { inputError, useVoiceInput } from "./voice-input";
import { useVoiceChoice } from "./voice-choices";
import {
  base64,
  Ear,
  languageOf,
  micProblem,
  listenIn,
  sentences,
  speak,
  stopSpeaking,
  timings,
  useLatest,
  voiceFor,
} from "./voice";

export type VoiceTarget = {
  home?: { agent: string };
  conversationId?: string;
  recipients: Agent[];
  choice?: Choice | null;
  source: DraftStore;
};

type Capture = "typing" | "ready" | "starting" | "listening" | "hearing" | "muted" | "idle";
type Reading = { id: string; said: number; text: string; started: boolean };
const whole = (s: string) => /[.!?।॥]["')\]]*$/.test(s.trim());

export function spokenText(message: Message) {
  let text = message.parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).join("\n\n");
  if (message.parts.some((p) => p.type === "card" && p.kind === "approval"))
    text += "\n\n" + t("It needs your yes on the screen.");
  return text.trim();
}

export function useVoiceCall(target: VoiceTarget, live: boolean) {
  const voices = useVoiceChoice();
  const [partial, caption] = useState("");
  const playback = useRef<AbortController | null>(null);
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
  const [reading, show] = useState<Reading | null>(null);
  const [readBack, setReadBack] = useState(true);
  const inputSettings = useVoiceInput();
  const { settings, change } = inputSettings;
  const { speed, hold } = settings;
  const [levels, level] = useState<number[]>([]);
  const ear = useRef<Ear | null>(null);
  const current = useRef<Reading | null>(null);
  const incoming = useRef(Promise.resolve());
  const startTime = useRef(0);
  const spoken = useRef(new Set<string>());
  const pending = useRef("");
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
  const preserve = (words: string) => {
    if (words) target.source.set((d) => ({ ...d, text: [d.text, words].filter(Boolean).join("\n\n") }));
  };
  const flush = () => {
    if (held.current) clearTimeout(held.current);
    preserve(pending.current);
    pending.current = "";
  };
  const interrupt = () => {
    const r = current.current;
    if (!r) return;
    current.current = null;
    if (ear.current) ear.current.over = false;
    playback.current?.abort();
    playback.current = null;
    stopSpeaking();
    show(null);
    void call("messages.heard", { id: r.id, upto: r.said }).catch(() => {});
  };
  const mute = () => {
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
    interrupt();
  };
  const suspend = () => {
    if (capture === "ready") return;
    setReadBack(false);
    if (capture === "typing") {
      interrupt();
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
    if (!online && (ear.current || current.current)) {
      latest.current.suspend();
    }
  }, [latest, online]);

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
  const deliver = async (words: string, endedAt: number, ctl: AbortController) => {
    ctl.signal.throwIfAborted();
    wait(true);
    startTime.current = endedAt;
    const id = roomRef.current;
    try {
      if (target.home && !id) {
        const { agent } = target.home;
        const active = await call("agents.get", { id: agent }, ctl.signal);
        ctl.signal.throwIfAborted();
        if (
          active.id !== agent ||
          active.state !== "active" ||
          active.hidden ||
          target.recipients.length !== 1 ||
          target.recipients[0]?.id !== agent
        )
          throw new EngineError({
            code: "conflict",
            message: t("This agent is unavailable. Close Voice mode and choose another agent."),
          });
      }
      if (id) {
        await call("messages.send", { conversation_id: id, text: words });
      } else {
        await startChat(
          { text: words, files: [], to: [], choice: target.choice ?? undefined },
          target.recipients.map((a) => a.id),
          {
            signal: ctl.signal,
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
    interrupt();
    // Do not play old history or replies received while the person
    // was still deciding what to send in an existing chat.
    if (after === null && roomRef.current) {
      const recent = await call("messages.list", { conversation_id: roomRef.current, limit: 1 }, ctl.signal);
      ctl.signal.throwIfAborted();
      setAfter(recent[0]?.seq ?? 0);
    }
    await deliver(words, performance.now(), ctl);
  };
  const begin = async (consent: VoiceStatus, privateMode: boolean) => {
    if (ear.current || !online || (hold && writing)) return;
    if (hold) interrupt();
    const ctl = new AbortController();
    token.current = ctl;
    const e = new Ear();
    ear.current = e;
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
          notice(t("No microphone signal. Check mute or choose another input."));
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
        if (active() && turn === stream) caption(part.transcript);
      });
      turn = stream;
      void stream.result.catch(() => {
        if (!active()) return;
        mute();
        fail(t("Live audio stopped. Try the local voice."));
      });
    };
    e.onStart = () => {
      if (!active()) return;
      interrupt();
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
          if (!active()) return preserve(text);
          if (!text) return;
          pending.current = [pending.current, text].filter(Boolean).join(" ");
          if (held.current) clearTimeout(held.current);
          if (!hold && !whole(pending.current)) {
            held.current = setTimeout(() => {
              if (!active() || e.hearing) return;
              flush();
              notice(t("I saved an unfinished sentence in your draft."));
            }, 2500);
            return;
          }
          const words = pending.current;
          pending.current = "";
          try {
            await deliver(words, endedAt, ctl);
          } catch (err) {
            preserve(words);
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
      e.over = !!current.current;
      setCapture("listening");
    } catch (err) {
      if (!active()) return;
      mute();
      setBlocked(startingMic && micProblem(err) === "blocked");
      fail(startingMic ? inputError(err, settings.deviceId) : asError(err).message);
    }
  };

  useEffect(() => {
    if (
      document.hidden ||
      !online ||
      !room ||
      after === null ||
      capture === "ready" ||
      capture === "starting" ||
      capture === "hearing" ||
      (hold && capture === "listening") ||
      (live && capture === "muted") ||
      writing ||
      current.current
    )
      return;
    // Let the transcript paint before reading it. A quick close or a fresh
    // utterance in this frame cancels the pending read before any audio starts.
    const frame = requestAnimationFrame(() => {
      if (document.hidden || ear.current?.hearing || current.current) return;
      for (const m of lines) {
        if (m.sender.kind !== "agent" || m.state === "writing" || spoken.current.has(m.id)) continue;
        spoken.current.add(m.id);
        wait(false);
        if (m.state !== "complete") continue;
        const text = spokenText(m);
        if (!text || !readBack) continue;
        const local = voices.local(m.sender.agent_id) ?? voiceFor(languageOf(text));
        if (!live && !local?.localService) {
          notice(t("No local voice for this language. You can read the reply below."));
          continue;
        }
        const r: Reading = { id: m.id, text, said: 0, started: false };
        current.current = r;
        if (ear.current) ear.current.over = true;
        show({ ...r });
        const ctl = new AbortController();
        playback.current = ctl;
        const events = {
          started: () => {
            if (current.current !== r) return;
            r.started = true;
            show({ ...r });
            if (startTime.current) timings.spoke.push(Math.round(performance.now() - startTime.current));
          },
          progress: (n: number) => {
            if (current.current === r) {
              r.said = n;
              show({ ...r });
            }
          },
        };
        const localRead = () => speak(m.id, text, { ...events, rate: speed, voice: local ?? undefined });
        const play = live
          ? readLive(call, ctl.signal, text, voices.remote(m.sender.agent_id), speed, events).catch(() => {
              if (current.current === r && !r.started && local?.localService) {
                notice(t("Live playback failed. Reading on this device instead."));
                return localRead();
              }
              return { all: false };
            })
          : localRead();
        void play.then((result) => {
          if (current.current !== r) return;
          playback.current = null;
          current.current = null;
          if (ear.current) ear.current.over = false;
          if (!result.all) notice(t("Playback stopped. Read the reply below."));
          show(null);
        });
        break;
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [online, room, after, capture, writing, readBack, speed, lines, reading, live, voices, call, hold]);

  const speaking = reading?.started;
  const sentence = useMemo(
    () => (reading ? sentences(reading.text).find((s) => s.end > reading.said) : null),
    [reading],
  );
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
    release,
    writing,
    speaking,
    sentence,
    online,
    readBack,
    togglePlayback: () => {
      if (readBack) interrupt();
      setReadBack(!readBack);
    },
    begin,
    mute,
    interrupt,
    reading,
    stop,
  };
}
