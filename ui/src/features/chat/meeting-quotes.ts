import type { MeetingLine, MeetingTranscript } from "@/contracts";
import { t } from "@/i18n";

export function speakerLabel(line: MeetingLine, parts: boolean, name = line.name) {
  const speaker = name || t("Speaker {number}", { number: line.participant_id });
  const seconds = line.seconds;
  const at = seconds == null ? "" : Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
  return [parts && t("Part {n}", { n: line.recording }), at, speaker].filter(Boolean).join(" · ");
}

// Keep each quotation on one line, even if a speaker name contains a line break or direction override.
function clip(value: string, limit: number) {
  const plain = value.replace(/[\p{Cc}\p{Bidi_Control}\s]+/gu, " ").trim();
  if (plain.length <= limit) return plain;
  const chars = Array.from(plain.slice(0, limit * 2));
  return chars.length > limit ? chars.slice(0, limit).join("") + "…" : plain;
}

// These are quotations from the open transcript, never inferred decisions or assignments.
const cue =
  /[?？]|\b(agreed|decided|deadline|due|will|next steps?)\b|तय|फ़ैसला|फैसला|सहमति|समय सीमा|करेंग|करूँ|अगला कदम/iu;

export function canSaveTranscript(transcript: MeetingTranscript) {
  return (
    transcript.live == null &&
    !transcript.lines.some((line) => line.valid_for_ms != null || ("chat" in line && line.chat === true))
  );
}

export function meetingQuotes(transcript: MeetingTranscript) {
  const { lines } = transcript;
  if (!canSaveTranscript(transcript)) return "";
  const parts = lines.some((line) => line.recording > 1);
  const recent: string[] = [];
  const relevant: string[] = [];
  for (let i = lines.length - 1; i >= 0 && relevant.length < 5; i--) {
    const line = lines[i]!;
    const text = clip(line.text, 300);
    if (!text) continue;
    const label = speakerLabel(line, parts, clip(line.name ?? "", 60));
    const quote = label + "\n> " + text;
    if (recent.length < 5) recent.push(quote);
    if (cue.test(text)) relevant.push(quote);
  }
  if (!recent.length) return "";
  return [
    t("Transcript excerpts only. No AI summary."),
    ...(transcript.incomplete ? [t("Only part of this transcript is available here.")] : []),
    ...(relevant.length ? relevant : recent).reverse(),
  ].join("\n\n");
}
