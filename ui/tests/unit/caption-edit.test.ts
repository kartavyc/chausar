import { expect, it } from "vitest";
import { checkLines, insertion, line, millis, startingLine } from "@/features/content/caption-edit";

it("keeps millisecond caption times and accepts decimal commas", () => {
  const cue = { start_ms: 23, end_ms: 1156, text: "सुबह 11 बजे" };
  expect(checkLines([line(cue)], 1200)).toEqual({ cues: [cue] });
  expect(millis("1,156")).toBe(1156);
  for (const n of ["NaN", "1.0001", "0x12", "", "-1", "Infinity", "2e3"]) expect(millis(n)).toBeNaN();
});

it("does not accept overlapping lines, extra timing markers, missing text or time beyond the clip", () => {
  const a = { start: "0", end: "1", text: "Start" };
  const b = { start: "1", end: "2", text: "End" };
  expect(checkLines([a, b], 2000).error).toBeUndefined();
  for (const invalid of [
    { text: " " },
    { text: "a\n\nb" },
    { text: "-->" },
    { start: "0.999" },
    { start: "2" },
    { end: "2.001" },
  ]) {
    expect(checkLines([a, { ...b, ...invalid }], 2000).error?.index).toBe(1);
  }
  expect(checkLines([], 2000)).toEqual({ cues: [] });
});

it("makes a caption in the available gap or splits one line without moving neighbouring times", () => {
  const q = { start_ms: 300, end_ms: 1500, text: "Review" };
  expect(insertion([q], 100, 2000)).toMatchObject({
    split: false,
    index: 0,
    entry: { start: "0.1", end: "0.3" },
  });
  expect(insertion([q], 900, 2000)).toMatchObject({
    split: true,
    index: 1,
    entry: { start: "0.9", end: "1.5" },
  });
  expect(insertion([q], 1500, 2000)).toMatchObject({ split: false, index: 1, entry: { end: "2" } });
  expect(insertion([q], 300, 2000)).toBeNull();
  expect(startingLine(4500, 4500)).toEqual({ start: "2.5", end: "4.5", text: "" });
});
