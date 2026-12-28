import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import type { Message } from "@/contracts";
import { useCall } from "@/engine";
import { t } from "@/i18n";
import { type Ear, languageOf, sentences, speak, stopSpeaking, timings, useLatest, voiceFor } from "./voice";
import { useVoiceChoice } from "./voice-choices";
import { readLive } from "./voice-stream";

type Reading = { id: string; agent: string; said: number; text: string; started: boolean };

export function spokenText(message: Message) {
  let text = message.parts.flatMap((p) => (p.type === "text" ? [p.text] : [])).join("\n\n");
  if (message.parts.some((p) => p.type === "card" && p.kind === "approval"))
    text += "\n\n" + t("It needs your yes on the screen.");
  return text.trimEnd();
}

function unchanged(lines: Message[], r: Reading) {
  const m = lines.find((m) => m.id === r.id);
  return (
    m?.sender.kind === "agent" &&
    m.sender.agent_id === r.agent &&
    m.state === "complete" &&
    spokenText(m) === r.text
  );
}

/** A bookmark belongs to this call and this exact answer. A noise or a
 * playback command can pause the speaker without writing to the chat. */
export function useVoicePlayback({
  lines,
  ear,
  enabled,
  live,
  liveVoices,
  speed,
  startTime,
  wait,
  notice,
}: {
  lines: Message[];
  ear: RefObject<Ear | null>;
  enabled: boolean;
  live: boolean;
  liveVoices?: readonly string[];
  speed: number;
  startTime: RefObject<number>;
  wait: (value: boolean) => void;
  notice: (message: string) => void;
}) {
  const call = useCall();
  const voices = useVoiceChoice();
  const latest = useLatest(lines);
  const [reading, show] = useState<Reading | null>(null);
  const [readBack, setReadBack] = useState(true);
  const current = useRef<Reading | null>(null);
  const playback = useRef<AbortController | null>(null);
  const spoken = useRef(new Set<string>());
  const bookmark = useRef<Reading | null>(null);
  const [paused, mark] = useState<Reading | null>(null);
  const [requested, request] = useState(false);

  const interrupt = () => {
    request(false);
    const r = current.current;
    if (!r) return null;
    current.current = null;
    playback.current?.abort();
    playback.current = null;
    stopSpeaking();
    show(null);
    bookmark.current = r;
    mark(r);
    return r;
  };
  const resume = () => {
    if (!bookmark.current) return false;
    notice("");
    request(true);
    return true;
  };
  // Commit the interruption before the next message or on leaving. Reporting
  // it at the first loud sound would permanently record false interruptions.
  const finish = () => {
    interrupt();
    const r = bookmark.current;
    bookmark.current = null;
    mark(null);
    if (r && unchanged(latest.current, r))
      return call("messages.heard", { id: r.id, upto: r.said }).catch(() => {});
  };
  useEffect(() => {
    if (document.hidden || !enabled || current.current) return;
    // A close or fresh utterance in this frame cancels the pending read.
    const frame = requestAnimationFrame(() => {
      if (document.hidden || ear.current?.hearing || current.current || paused !== bookmark.current) return;
      if (paused && !unchanged(lines, paused)) {
        bookmark.current = null;
        mark(null);
        request(false);
        notice(t("The reply changed. Check the chat before reading it again."));
        return;
      }
      if (paused && !requested) return;
      for (const m of lines) {
        if (m.sender.kind !== "agent" || m.state === "writing") continue;
        if (paused ? paused.id !== m.id : spoken.current.has(m.id)) continue;
        spoken.current.add(m.id);
        wait(false);
        if (m.state !== "complete") continue;
        const text = spokenText(m);
        if (!text || !readBack) continue;
        const agent = m.sender.agent_id;
        const local = voices.local(agent) ?? voiceFor(languageOf(text));
        const onlineVoice = live ? voices.remote(agent, liveVoices ?? []) : undefined;
        if (!onlineVoice && !local?.localService) {
          notice(t("No local voice for this language. You can read the reply below."));
          if (paused) request(false);
          continue;
        }
        // Speech reports progress in the suffix. Keep the transcript highlight
        // and messages.heard in UTF-16 units of the entire original answer.
        const offset = paused?.said ?? 0;
        const rest = text.slice(offset);
        const r: Reading = { id: m.id, agent, text, said: offset, started: false };
        current.current = r;
        bookmark.current = null;
        mark(null);
        request(false);
        show({ ...r });
        const ctl = new AbortController();
        playback.current = ctl;
        const events = {
          started: () => {
            if (current.current !== r) return;
            r.started = true;
            show({ ...r });
            if (!paused && startTime.current)
              timings.spoke.push(Math.round(performance.now() - startTime.current));
          },
          progress: (n: number) => {
            if (current.current === r) {
              r.said = offset + n;
              show({ ...r });
            }
          },
        };
        const localRead = () => speak(m.id, rest, { ...events, rate: speed, voice: local ?? undefined });
        if (live && !onlineVoice) notice(t("Live playback failed. Reading on this device instead."));
        const play = onlineVoice
          ? readLive(call, ctl.signal, rest, onlineVoice, speed, events).catch(() => {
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
          if (!result.all) {
            bookmark.current = r;
            mark(r);
            notice(t("Playback stopped. Resume or read the reply below."));
          }
          show(null);
        });
        break;
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [
    enabled,
    readBack,
    speed,
    lines,
    reading,
    live,
    liveVoices,
    voices,
    call,
    ear,
    wait,
    notice,
    startTime,
    paused,
    requested,
  ]);

  const sentence = useMemo(
    () => (reading ? sentences(reading.text).find((s) => s.end > reading.said) : null),
    [reading],
  );
  return {
    reading,
    sentence,
    readBack,
    setReadBack,
    interrupt,
    finish,
    resume,
    cancelResume: () => request(false),
    isReading: () => !!current.current,
    cutIn: () => {
      const r = interrupt();
      if (!r) return null;
      return r.started ? (sentences(r.text).find((s) => s.end > r.said)?.say ?? "") : "";
    },
    canResume: !!paused && enabled && readBack && !requested,
    togglePlayback: () => {
      if (readBack) void finish();
      setReadBack(!readBack);
    },
  };
}
