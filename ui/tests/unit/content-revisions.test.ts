import { expect, it } from "vitest";
import { rightsHi } from "@/features/content/rights-hi";
import { captionDraft } from "@/features/content/caption-draft";
import { sourceAt, sourceTrim } from "@/features/content/source-trim";
import type { Track } from "@/features/content/video-time";

it("recovers even incomplete Hindi timing without accepting unrelated project fields", () => {
  const draft = {
    version: 3,
    index: 0,
    lines: [{ start: "0,1", end: "", text: "नमस्ते" }],
    burn: true,
    style: { look: "boxed", size: 60 },
  };
  const recovered = captionDraft({
    ...draft,
    id: "other",
    tracks: [],
    style: { ...draft.style, asset_id: "other" },
  });
  expect(recovered).toEqual(draft);
  expect(recovered).not.toHaveProperty("tracks");
  expect(recovered?.style).not.toHaveProperty("asset_id");
  for (const bad of [
    { index: 1 },
    { version: 0 },
    { lines: [null] },
    { style: { size: 9999 } },
    { style: [] },
    { burn: "true" },
  ])
    expect(captionDraft({ ...draft, ...bad })).toBeNull();
  expect(captionDraft({ ...draft, lines: [] })).toMatchObject({ lines: [] });
});

it("trims both source edges after a split and speed change, moving later clips only on request", () => {
  const c = { id: "a", asset_id: "asset", start_ms: 1000, in_ms: 3000, out_ms: 9000, speed: 1.5 };
  const track: Track = {
    id: "voice",
    kind: "voiceover",
    clips: [c, { id: "b", start_ms: 5100 }, { id: "c", start_ms: 8000 }],
  };
  expect(sourceAt(c, 1000)).toBe(4500);
  const trim = sourceTrim(c, track, 4000, 10000, "4,5", "7.5", true);
  expect(trim).toEqual({
    length: 2000,
    changed: true,
    movable: true,
    edits: [
      { edit: "trim", clip_id: "a", in_ms: 4500, out_ms: 7500 },
      { edit: "move", clip_id: "b", start_ms: 3100 },
      { edit: "move", clip_id: "c", start_ms: 6000 },
    ],
  });
  expect(sourceTrim(c, track, 4000, 10000, "4.5", "7.5", false)?.edits).toHaveLength(1);
  for (const [a, b] of [
    ["-1", "1"],
    ["3", "3"],
    ["5", "3"],
    ["4", "10.001"],
    ["", "7"],
  ] as const)
    expect(sourceTrim(c, track, 4000, 10000, a, b, true)).toBeNull();
  track.clips[1]!.start_ms = 4900;
  expect(sourceTrim(c, track, 4000, 10000, "4", "6", true)).toMatchObject({
    movable: false,
    edits: [{ edit: "trim" }],
  });
  expect(c.in_ms).toBe(3000);
});

it("keeps the person in a Hindi refusal and leaves unknown rights messages alone", () => {
  expect(rightsHi("अ. वर्मा said no to being shown.")).toBe("अ. वर्मा ने दिखाए जाने से मना किया है।");
  expect(rightsHi("Custom finding")).toBe("Custom finding");
});
