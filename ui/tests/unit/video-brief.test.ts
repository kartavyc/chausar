import { expect, it } from "vitest";
import type { Asset, ContentProject, Me, Render } from "@/contracts";
import {
  checkCut,
  cutBody,
  cutSheet,
  differences,
  handoff,
  latestExport,
  matchesSource,
  mediaIds,
  privatePath,
  readBrief,
} from "@/features/content/video-brief";

const instruction = "अंत में दुकान का नाम दिखाएँ";
const edit_brief = { schema: 1, instruction, locale: "hi", at_ms: 1150, source_version: 7 };
const asset = {
  id: "ast_a",
  state: "active",
  name: "/Users/fixture/never-include.mov",
  sha256: "a".repeat(64),
  duration_ms: 9900,
  kind: "video",
  by: "private account",
  meta: { path: "/private/clip" },
  file_id: "file_abc",
} as unknown as Asset;
const media = new Map([[asset.id, asset]]);
const clip = {
  id: "take",
  asset_id: asset.id,
  in_ms: 2000,
  out_ms: 5200,
  start_ms: 300,
  speed: 2,
  volume: 0.5,
};
const cue = { start_ms: 400, end_ms: 1800, text: "चाय" };
const body = {
  width: 320,
  height: 180,
  tracks: [{ id: "main", kind: "video", volume: 0.5, clips: [clip] }],
  captions: { burn_in: true, language: "hi-IN", cues: [cue] },
  private_note: "invisible",
};
const source: ContentProject = {
  id: "prj_a",
  version: 7,
  state: "approved",
  title: "Internal",
  kind: "video",
  body,
  created_at: 1,
  updated_at: 5,
  by: "owner",
};
const first = { ...source, id: "prj_b", version: 1, parent_id: source.id, body: { ...body, edit_brief } };
const current = { ...first, version: 2, body };

it("reads a single immutable brief, keeping the complete editable timeline and checking its real parent", () => {
  expect(cutBody(first)).toEqual(source.body);
  expect(readBrief(first)).toEqual(edit_brief);
  expect(readBrief(current)).toBeNull();
  expect(matchesSource(first, source)).toBe(true);
  for (const patch of [
    { id: "other" },
    { version: 8 },
    { kind: "campaign" as const },
    { body: { ...body, tracks: [] } },
  ])
    expect(matchesSource(first, { ...source, ...patch })).toBe(false);
  for (const patch of [
    { schema: 2 },
    { at_ms: -1 },
    { at_ms: 1.1 },
    { source_version: 0 },
    { instruction: " " },
    { instruction: "x".repeat(1601) },
    { locale: "other" },
  ])
    expect(readBrief({ ...first, body: { ...body, edit_brief: { ...edit_brief, ...patch } } })).toBeNull();
});

it("projects only the reviewed fields, retaining source time, playback rate, caption locale and lineage", () => {
  const file = handoff(
    { ...first, body: { ...body, edit_brief: { ...edit_brief, secret: "invisible" } } },
    current,
    media,
  )!;
  expect(file).not.toMatch(/invisible|private|Users|file_abc|owner|Internal|approved/);
  expect(JSON.parse(file)).toMatchObject({
    format: "chausar.video-brief.v1",
    authority: "none",
    untrusted_content: {
      brief: edit_brief,
      sources: [{ asset_id: asset.id, sha256: asset.sha256 }],
      source: { project_id: source.id, version: 7 },
      working_copy: {
        project_id: current.id,
        version: 2,
        duration_ms: 1900,
        clips: [{ in_ms: 2000, out_ms: 5200, start_ms: 300, end_ms: 1900, speed: 2, volume: 0.25 }],
        language: "hi-IN",
        cues: [cue],
      },
    },
  });
});

it("counts exact removed and new lines even with repeats and insertions, and matches clips by identity", () => {
  const sheet = cutSheet(source, media);
  const intro = { ...cue, start_ms: 0, end_ms: 300 };
  const shifted = { ...cue, end_ms: 1810 };
  const revised = { ...sheet, clips: [{ ...sheet.clips[0]!, in_ms: 1400 }], cues: [intro, cue, shifted] };
  const delta = differences({ ...sheet, cues: [cue, cue] }, revised);
  expect(delta.clips).toHaveLength(1);
  expect(delta.clips[0]?.from?.in_ms).toBe(2000);
  expect(delta.clips[0]?.to?.in_ms).toBe(1400);
  expect(delta.added).toEqual([intro, shifted]);
  expect(delta.removed).toEqual([cue]);
  expect(differences(sheet, { ...sheet, clips: [] }).clips[0]?.to).toBeUndefined();
});

it("blocks paths even within caption text and refuses missing, archived or unrelated sources", () => {
  for (const path of [
    "see /Users/fake/one.mp4",
    "C:\\team\\foo",
    "file:///tmp/x",
    "\\\\share\\foo",
    "खोलें ~/video",
    "/home/test/a",
  ]) {
    expect(privatePath(path)).toBe(true);
    expect(
      handoff(first, { ...current, body: { ...body, captions: { cues: [{ ...cue, text: path }] } } }, media),
    ).toBeNull();
  }
  expect(privatePath("Use 1/4 second at 00:01.125")).toBe(false);
  expect(handoff(first, current, new Map())).toBeNull();
  expect(handoff(first, current, new Map([[asset.id, { ...asset, state: "archived" }]]))).toBeNull();
  expect(handoff(first, { ...current, id: "other" }, media)).toBeNull();
  expect(handoff(first, { ...current, parent_id: "other" }, media)).toBeNull();
});

it("uses only completed MP4s from the exact project version, regardless of list order", () => {
  const good = {
    project_id: current.id,
    project_version: 2,
    state: "done",
    asset_id: "one",
    created_at: 3,
    format: "mp4",
  } as Render;
  const bad = [
    { project_id: source.id },
    { project_version: 1 },
    { asset_id: null },
    { state: "rendering" },
    { format: "png" },
  ].map((p) => ({ ...good, ...p, created_at: 9 })) as Render[];
  expect(latestExport(current, bad)).toBeUndefined();
  expect(latestExport(current, [good, ...bad, { ...good, created_at: 6, asset_id: "two" }])?.asset_id).toBe(
    "two",
  );
});

it("checks live access, bytes, version, state and cancellation before releasing reviewed data", async () => {
  const editor: Me = { role: "member", device_id: "editor" };
  const check = (a: Asset, p: ContentProject, signal = new AbortController().signal, me: Me = editor) =>
    checkCut(
      (async (op: string) =>
        op === "content.asset_get" ? { asset: a } : op === "people.me" ? me : p) as Parameters<
        typeof checkCut
      >[0],
      current,
      media,
      mediaIds(current),
      signal,
      editor,
    );
  expect(await check(asset, current)).toBe(true);
  for (const me of [
    { ...editor, device_id: "other" },
    { ...editor, role: "viewer" as const },
    { ...editor, may: ["content.project_get"] },
  ])
    expect(await check(asset, current, undefined, me)).toBe(false);
  expect(await check(asset, current, AbortSignal.abort())).toBe(false);
  for (const patch of [{ sha256: "other" }, { id: "other" }, { duration_ms: 1300 }])
    expect(await check({ ...asset, ...patch }, current)).toBe(false);
  for (const patch of [{ version: 3 }, { state: "archived" as const }, { body: {} }, { brand_id: "other" }])
    expect(await check(asset, { ...current, ...patch })).toBe(false);
  await expect(
    checkCut(
      async () => {
        throw new Error("denied");
      },
      current,
      media,
      [asset.id],
      new AbortController().signal,
      editor,
    ),
  ).rejects.toThrow("denied");
});
