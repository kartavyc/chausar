import { useLayoutEffect, useMemo, useRef } from "react";
import { useHasAll } from "@/engine";
import { useVoice, VoiceButtons } from "@/features/chat/talk";
import { canRecord } from "@/features/chat/voice";
import { t } from "@/i18n";
import { useMay } from "@/shell/role";

export function appendWords(text: string, words: string) {
  return text + (text && !/\s$/.test(text) ? " " : "") + words;
}

export function useDraftVoice(destination: string | null, append: (words: string) => void) {
  const allowed = useMay("voice.hear") && destination !== null;
  const draftKey = allowed ? destination : "";
  // Stopping the mic does not cancel an already submitted utterance. Returning
  // to the same address must not revive a take from a previous visit.
  const visit = useMemo(() => ({ draftKey }), [draftKey]);
  const current = useRef<typeof visit | null>(null);
  useLayoutEffect(() => {
    current.current = visit;
    return () => {
      current.current = null;
    };
  }, [visit]);
  const voice = useVoice({
    draftKey,
    add: (words) => {
      if (allowed && current.current === visit) append(words);
    },
  });
  return { allowed, voice, listening: !!voice.mode || voice.stage === "writing" };
}

export function MailDictation({
  voice,
  disabled,
}: {
  voice: ReturnType<typeof useVoice>;
  disabled: boolean;
}) {
  const supported = useHasAll(["voice.status", "voice.hear"]);
  return supported && canRecord ? (
    <VoiceButtons v={voice} disabled={disabled} />
  ) : (
    <p className="text-sm text-fg2">{t("Dictation is unavailable here. You can still type your email.")}</p>
  );
}
