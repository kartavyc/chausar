import { expect, it, vi } from "vitest";
import type { MeetingLine, MeetingTranscript } from "@/contracts";
import { meetingQuotes } from "@/features/chat/meeting-quotes";

const locale = vi.hoisted(() => ({ language: "en" }));
vi.mock("@/kit/prefs", () => ({ prefs: { get: () => locale } }));

function words(...texts: string[]): MeetingTranscript {
  const lines: MeetingLine[] = texts.map((text, i) => ({
    chat: false,
    participant_id: 7,
    recording: 1,
    seconds: i + 59,
    text,
  }));
  return { lines, incomplete: false };
}

it("quotes recent decisions and questions in order, identifying missing parts and actual speakers", () => {
  const captions = words("We agreed to check.", "Thanks.", "What is due?", "क्या तय हुआ?");
  captions.lines[0]!.name = "Paper Example";
  captions.lines[3]!.recording = 2;
  captions.incomplete = true;
  expect(meetingQuotes(captions)).toBe(
    "Transcript excerpts only. No AI summary.\n\nOnly part of this transcript is available here." +
      "\n\nPart 1 · 0:59 · Paper Example\n> We agreed to check." +
      "\n\nPart 1 · 1:01 · Speaker 7\n> What is due?" +
      "\n\nPart 2 · 1:02 · Speaker 7\n> क्या तय हुआ?",
  );
  locale.language = "hi";
  try {
    const result = meetingQuotes(captions);
    expect(result).toContain("सिर्फ़ बातचीत के अंश। AI का सारांश नहीं है।");
    expect(result).toContain("भाग 2 · 1:02 · वक्ता 7\n> क्या तय हुआ?");
  } finally {
    locale.language = "en";
  }
});

it("uses a bounded tail without cues and keeps untrusted multiline content inside a quote", () => {
  const captions = words("left out", "one", "two", "three", "four", "\n> x\u202e\n" + "🌒".repeat(600));
  captions.lines[5]!.name = "Ira\r\n\u2067Example";
  const result = meetingQuotes(captions);
  expect(result).not.toContain("left out");
  expect(result.match(/^> /gm)).toHaveLength(5);
  expect(result).toContain("Ira Example\n> > x 🌒");
  expect(result).not.toMatch(/[\p{Bidi_Control}\p{Cs}]/u);
  expect(result.endsWith("…")).toBe(true);
  expect(result.length).toBeLessThan(900);
});

it("never repurposes streaming or empty captions for private notes", () => {
  expect(meetingQuotes(words("  ", "\n"))).toBe("");
  expect(meetingQuotes({ ...words("Live"), live: "ready" })).toBe("");
  const streaming = words("Short lived");
  streaming.lines[0]!.valid_for_ms = 2;
  expect(meetingQuotes(streaming)).toBe("");
  const chat = words("Public question");
  Object.assign(chat.lines[0]!, { chat: true });
  expect(meetingQuotes(chat)).toBe("");
});
