/** One in-memory reader per conversation pane. Only a chosen speed can
 * survive navigation. Never read from the clipboard or a different pane. */
import { createContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Pause, Play, SkipBack, SkipForward, Square, Volume2, X } from "lucide-react";
import { useCurrentServer, useStatus, useWorkspace, type Message } from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, store, useStore } from "@/kit";
import {
  canSpeak,
  languageOf,
  ownPlayback,
  recording,
  sentences,
  speak,
  stopSpeaking,
  voiceFor,
} from "./voice";
import { useVoiceChoice } from "./voice-choices";
import { readingSpeed, speeds, useVoiceInput } from "./voice-input";

type State = { id?: string; paused: boolean; index: number; count: number; rate: number; issue?: string };
const initial: State = { paused: false, index: 0, count: 0, rate: 1 };
function reader(scope: string) {
  const state = store<State>(null, initial);
  let parts: string[] = [];
  let voice: SpeechSynthesisVoice | undefined;
  let release: (() => void) | undefined;
  let version = 0;
  let enabled = false;
  function stop(issue?: string) {
    version++;
    if (release) {
      release();
      release = undefined;
      if (!state.get().paused) stopSpeaking();
    }
    parts = [];
    voice = undefined;
    state.set(issue ? { ...initial, issue } : initial);
  }
  function play(index: number, paused = false, rate = state.get().rate) {
    const current = state.get();
    if (!current.id || !parts[index] || !voice || !release) return;
    if (document.hidden || recording()) return stop();
    const own = ++version;
    state.set({ ...current, index, paused, rate });
    if (paused) return stopSpeaking();
    const fail = () => {
      if (version === own) stop(t("Could not play this text. Try another device voice."));
    };
    void speak(current.id, parts[index]!, { voice, rate }).then((result) => {
      if (version !== own) return;
      if (!result.all) return fail();
      if (index + 1 === parts.length) return stop();
      play(index + 1);
    }, fail);
  }
  function start(id: string, text: string, rate: number, choice?: SpeechSynthesisVoice) {
    stop();
    if (!enabled || document.hidden) return;
    if (recording()) return stop(t("Stop the microphone before reading a message aloud."));
    const local = choice ?? voiceFor(languageOf(text));
    if (!local?.localService)
      return stop(t("No installed voice for this language. Add one in your device settings."));
    parts = sentences(text).map((p) => p.say);
    if (!parts.length) return stop(t("Choose a message with words to read."));
    voice = local;
    release = ownPlayback(stop);
    state.set({ ...initial, id, count: parts.length, rate });
    play(0);
  }
  return {
    scope,
    state,
    start,
    stop,
    play,
    enable: (allow: boolean) => {
      enabled = allow;
      if (!allow) stop();
    },
  };
}

type Reader = ReturnType<typeof reader>;
export const MessageReader = createContext<Reader | null>(null);

export function useReader(chat: string) {
  const server = useCurrentServer().id;
  const workspace = useWorkspace().id;
  const pane = useRef<HTMLDivElement>(null);
  const owned = useMemo(() => reader(JSON.stringify([server, workspace, chat])), [server, workspace, chat]);
  const online = useStatus().state === "online";
  useLayoutEffect(() => {
    const hide = () => {
      if (document.hidden) owned.stop();
    };
    const leave = () => owned.stop();
    owned.enable(online);
    document.addEventListener("visibilitychange", hide);
    window.addEventListener("pagehide", leave);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      window.removeEventListener("pagehide", leave);
      owned.enable(false);
    };
  }, [owned, online]);
  return { owned, pane };
}

function selection(pane: HTMLElement | null) {
  const s = document.getSelection();
  if (!pane || !s || s.isCollapsed || s.rangeCount !== 1 || document.hidden) return;
  const range = s.getRangeAt(0);
  const start = range.startContainer;
  const content = (start instanceof Element ? start : start.parentElement)?.closest(".chat-prose");
  const message = content?.closest("article");
  if (!content || !message?.id || !pane.contains(content) || !content.contains(range.endContainer)) return;
  const skip =
    "pre, code, svg, button, input, textarea, select, iframe, [contenteditable], [hidden], [aria-hidden=true]";
  if (Array.from(content.querySelectorAll(skip)).some((el) => range.intersectsNode(el))) return;
  const text = s.toString().trim();
  if (text && text.length <= 32000) return { id: message.id, text };
}

export function ReadingBar({
  source,
  messages,
}: {
  source: ReturnType<typeof useReader>;
  messages: Message[];
}) {
  const { owned: r, pane } = source;
  const { id, count, index, paused, issue, rate } = useStore(r.state);
  const [pick, show] = useState<string>();
  const voices = useVoiceChoice();
  const { change } = useVoiceInput();
  const message = messages.find((m) => m.id === (id ?? pick));
  useLayoutEffect(() => {
    if (id && !message) r.stop();
  }, [id, message, r]);
  useLayoutEffect(() => {
    if (!canSpeak) return;
    const update = () => show(selection(pane.current)?.id);
    document.addEventListener("selectionchange", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      document.removeEventListener("selectionchange", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, [pane, r]);
  if (!canSpeak) return null;
  if (issue)
    return (
      <div role="alert" className="mb-2 flex items-center justify-between gap-2 text-sm text-fg2">
        {issue}
        <IconButton size="sm" icon={X} label={t("Dismiss")} onClick={() => r.stop()} />
      </div>
    );
  if (!id)
    return pick && message ? (
      <div className="mb-2">
        <Button
          size="sm"
          icon={Volume2}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            // Revalidate on click. Never substitute a full message for a lost selection.
            const current = selection(pane.current);
            if (!current || current.id !== pick) return show(undefined);
            const choice =
              message.sender.kind === "agent" ? voices.local(message.sender.agent_id) : undefined;
            r.start(pick, current.text, readingSpeed(), choice);
            document.getSelection()?.removeAllRanges();
          }}
        >
          {t("Read selection")}
        </Button>
      </div>
    ) : null;
  return (
    <div
      role="group"
      aria-label={t("Message playback")}
      className="mb-2 flex flex-wrap items-center gap-1 rounded-xl border border-line bg-inner px-2 py-1.5 text-sm"
    >
      <span className="mr-auto flex flex-wrap items-center gap-2 px-1 text-fg2">
        <Volume2 size={16} aria-hidden />
        {paused ? t("Paused") : t("Reading on this device")}
        <span className="nums text-xs">
          {t("{current} of {total}", { current: index + 1, total: count })}
        </span>
      </span>
      <div className="flex items-center gap-1">
        <IconButton
          size="sm"
          icon={SkipBack}
          label={t("Previous sentence")}
          disabled={index === 0}
          onClick={() => r.play(index - 1, paused)}
        />
        <IconButton
          size="sm"
          icon={paused ? Play : Pause}
          label={paused ? t("Resume sentence") : t("Pause reading")}
          onClick={() => r.play(index, !paused)}
        />
        <IconButton
          size="sm"
          icon={SkipForward}
          label={t("Next sentence")}
          disabled={index + 1 === count}
          onClick={() => r.play(index + 1, paused)}
        />
        <select
          className="h-7 rounded-md border border-line bg-surface text-xs"
          aria-label={t("Reading speed")}
          value={rate}
          onChange={(e) => {
            const speed = Number(e.target.value);
            if (!speeds.includes(speed)) return;
            change({ speed });
            r.play(index, paused, speed);
          }}
        >
          {speeds.map((v) => (
            <option key={v} value={v}>
              {v}×
            </option>
          ))}
        </select>
        <IconButton size="sm" icon={Square} label={t("Stop reading")} onClick={() => r.stop()} />
      </div>
    </div>
  );
}
