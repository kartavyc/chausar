import { test, expect } from "vitest";
import { readSpeech, sequence, stamp, validSpeech } from "../../src/features/content/word-sequence";
const file = { id: "ast_1", duration_ms: 16000 };
const raw =
  "WEBVTT\n\n00:01.250 --> 00:03.000\n<i>First</i> line\n\n00:03.000 --> 00:04.000\nSecond\n\n00:14.600 --> 00:16.000\nनमस्ते";
test("a short cut starts at zero, joins touching lines and keeps corrections aligned when moved", () => {
  const speech = readSpeech(raw, file.duration_ms)!;
  expect(speech[0]?.text).toBe("First line");
  const result = sequence(file, speech, [2, 0, 1], "portrait", true)!;
  expect(result.tracks[0]?.clips).toMatchObject([
    { asset_id: "ast_1", start_ms: 0, in_ms: 14600, out_ms: 16000 },
    { asset_id: "ast_1", start_ms: 1400, in_ms: 1250, out_ms: 4000 },
  ]);
  expect(result.captions.cues).toEqual([
    { start_ms: 0, end_ms: 1400, text: "नमस्ते" },
    { start_ms: 1400, end_ms: 3150, text: "First line" },
    { start_ms: 3150, end_ms: 4150, text: "Second" },
  ]);
  expect(speech[0]?.start_ms).toBe(1250);
  expect(stamp(3750123)).toBe("1:02:30.123");
});
test("rejects unreadable timings, overlap, bad selection and duplicate cues", () => {
  for (const sample of [
    "",
    raw.replace("00:01.250", "junk"),
    raw.replace("00:14.600", "00:03.500"),
    raw.replace("00:14.600", "00:16.000"),
    raw.replace("00:16.000", "00:16.001"),
    raw.replace("नमस्ते", ""),
    raw.replace("Second", "Second --> bad"),
  ]) {
    expect(readSpeech(sample, 16000)).toBeNull();
  }
  const speech = readSpeech(raw, 16000)!;
  for (const order of [[], [3], [2, 2], [-1, 0]])
    expect(sequence(file, speech, order, "portrait", true)).toBeNull();
  expect(validSpeech([{ text: "x", start_ms: 4, end_ms: 3 }], 100)).toBe(false);
  expect(readSpeech("\ufeff1\r\n00:00:05,600 --> 00:00:06,800\r\nRead\r\nthis", 16000)).toEqual([
    { start_ms: 5600, end_ms: 6800, text: "Read this" },
  ]);
});
