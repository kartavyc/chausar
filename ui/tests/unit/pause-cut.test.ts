import { describe, expect, it } from "vitest";
import type { Asset } from "@/contracts";
import {
  applyPausePlan,
  defaultSpeechTrack,
  findPauses,
  planPauseCut,
  speechTracks,
  validCuesForPauses,
} from "@/features/content/pause-cut";
import type { Timeline } from "@/features/content/video-time";

function videoAsset(id: string, duration_ms: number, has_audio = true): Asset {
  return {
    id,
    name: `${id}.mp4`,
    kind: "video",
    mime: "video/mp4",
    size: 1024,
    sha256: "a".repeat(64),
    state: "active",
    tags: [],
    duration_ms,
    meta: { has_audio },
    provenance: { origin: "uploaded" },
    rights: {},
    created_at: 0,
    updated_at: 0,
  } as unknown as Asset;
}

describe("pause detection and cutting", () => {
  it("finds leading, between-line and trailing pauses with padding and cuts them cleanly", () => {
    const media = new Map([["ast_1", videoAsset("ast_1", 8000)]]);
    const tl: Timeline = {
      width: 1080,
      height: 1920,
      tracks: [
        {
          id: "main",
          kind: "video",
          clips: [{ id: "c1", asset_id: "ast_1", start_ms: 0, in_ms: 0, out_ms: 8000 }],
        },
      ],
      captions: {
        burn_in: true,
        cues: [
          { start_ms: 1200, end_ms: 2000, text: "Welcome" },
          { start_ms: 2400, end_ms: 3000, text: "Short breath" },
          { start_ms: 5200, end_ms: 6400, text: "Key result" },
        ],
      },
    };

    const plan = planPauseCut(tl, "main", media, { minPauseMs: 800, padMs: 120 })!;
    expect(plan.pauses.map((p) => [p.kind, p.cut_start_ms, p.cut_end_ms, p.saved_ms])).toEqual([
      ["leading", 0, 1080, 1080],
      ["between", 3120, 5080, 1960],
      ["trailing", 6520, 8000, 1480],
    ]);
    expect(plan.savedMs).toBe(4520);
    expect(plan.beforeMs).toBe(8000);
    expect(plan.afterMs).toBe(3480);

    const next = applyPausePlan(tl, plan);
    expect(next.tracks[0]?.clips).toMatchObject([
      { id: "c1", asset_id: "ast_1", start_ms: 0, in_ms: 1080, out_ms: 3120, fade_in_ms: 0, fade_out_ms: 0 },
      {
        id: "c1-p2",
        asset_id: "ast_1",
        start_ms: 2040,
        in_ms: 5080,
        out_ms: 6520,
        fade_in_ms: 0,
        fade_out_ms: 0,
      },
    ]);
    expect(next.captions?.cues).toEqual([
      { start_ms: 120, end_ms: 920, text: "Welcome" },
      { start_ms: 1320, end_ms: 1920, text: "Short breath" },
      { start_ms: 2160, end_ms: 3360, text: "Key result" },
    ]);
    expect(plan.captionChanges).toHaveLength(3);
    // Re-running with the same threshold leaves no long pauses behind.
    expect(findPauses(next, "main", media, { minPauseMs: 800, padMs: 120 })).toEqual([]);
  });

  it("keeps unselected pauses intact and preserves speed scaling and multi-clip continuity", () => {
    const media = new Map([
      ["ast_a", videoAsset("ast_a", 6000)],
      ["ast_b", videoAsset("ast_b", 4000)],
    ]);
    const tl: Timeline = {
      width: 1920,
      height: 1080,
      tracks: [
        {
          id: "main",
          kind: "video",
          clips: [
            { id: "c1", asset_id: "ast_a", start_ms: 0, in_ms: 1000, out_ms: 5000, speed: 2 },
            { id: "c2", asset_id: "ast_b", start_ms: 2000, in_ms: 0, out_ms: 1000 },
            { id: "c3", asset_id: "ast_b", start_ms: 3000, in_ms: 1000, out_ms: 4000 },
          ],
        },
        {
          id: "music",
          kind: "music",
          clips: [{ id: "m1", asset_id: "ast_b", start_ms: 0, out_ms: 6000 }],
        },
      ],
      captions: {
        burn_in: false,
        cues: [
          { start_ms: 100, end_ms: 800, text: "Fast intro" },
          { start_ms: 3500, end_ms: 4600, text: "Main point" },
        ],
      },
    };

    const all = findPauses(tl, "main", media, { minPauseMs: 800, padMs: 100 });
    expect(all).toHaveLength(2); // between (800..3500) and trailing (4600..6000)

    // Keep the trailing pause, only cut the middle pause spanning c1, all of c2, and part of c3.
    const kept = new Set([all[1]!.id]);
    const plan = planPauseCut(tl, "main", media, { minPauseMs: 800, padMs: 100 }, kept)!;
    expect(plan.hasOtherTracks).toBe(true);
    expect(plan.cuts).toHaveLength(1);
    expect(plan.savedMs).toBe(2500);
    expect(plan.nextTracks[0]?.clips).toMatchObject([
      // c1 ran 0..2000 at 2x (source 1000..5000), trimmed at 900 ms -> source out_ms = 1000 + 1800 = 2800.
      { id: "c1", start_ms: 0, in_ms: 1000, out_ms: 2800, speed: 2 },
      // c2 (2000..3000) was completely inside the cut (900..3400) and dropped.
      // c3 (3000..6000) starts at 3400 -> new start 900, in_ms = 1400, out_ms = 4000.
      { id: "c3", start_ms: 900, in_ms: 1400, out_ms: 4000 },
    ]);
    // Music track stays untouched.
    expect(plan.nextTracks[1]).toEqual(tl.tracks[1]);
    expect(plan.nextCues).toEqual([
      { start_ms: 100, end_ms: 800, text: "Fast intro" },
      { start_ms: 1000, end_ms: 2100, text: "Main point" },
    ]);
  });

  it("blocks pauses that cross a transition or overlapping clips while allowing clean pauses", () => {
    const media = new Map([["ast_1", videoAsset("ast_1", 6000)]]);
    const tl: Timeline = {
      width: 1080,
      height: 1920,
      tracks: [
        {
          id: "main",
          kind: "video",
          clips: [
            { id: "c1", asset_id: "ast_1", start_ms: 0, in_ms: 0, out_ms: 2400 },
            {
              id: "c2",
              asset_id: "ast_1",
              start_ms: 2000,
              in_ms: 2000,
              out_ms: 6000,
              transition: { kind: "crossfade", ms: 400 },
            },
          ],
        },
      ],
      captions: {
        burn_in: false,
        cues: [
          { start_ms: 100, end_ms: 1000, text: "Opening" },
          { start_ms: 3000, end_ms: 4000, text: "Middle" },
        ],
      },
    };

    const plan = planPauseCut(tl, "main", media, { minPauseMs: 800, padMs: 100 })!;
    expect(plan.pauses).toHaveLength(2);
    expect(plan.pauses[0]?.blocked).toBe("transition");
    expect(plan.pauses[1]?.blocked).toBeUndefined();
    expect(plan.cuts.map((c) => c.kind)).toEqual(["trailing"]);
    expect(plan.savedMs).toBe(1900);
  });

  it("selects the default speech track and rejects invalid overlapping captions", () => {
    const img = {
      ...videoAsset("img_1", 0, false),
      kind: "image",
      duration_ms: null,
      meta: {},
    } as unknown as Asset;
    const voice = { ...videoAsset("vo_1", 5000, true), kind: "audio" } as unknown as Asset;
    const media = new Map([
      ["img_1", img],
      ["vo_1", voice],
    ]);
    const tl: Timeline = {
      width: 1080,
      height: 1920,
      tracks: [
        {
          id: "main",
          kind: "video",
          clips: [{ id: "i1", asset_id: "img_1", start_ms: 0, duration_ms: 5000 }],
        },
        {
          id: "voice",
          kind: "voiceover",
          clips: [{ id: "v1", asset_id: "vo_1", start_ms: 0, out_ms: 5000 }],
        },
        { id: "titles", kind: "text", clips: [{ id: "t1", text: "Title", start_ms: 0, duration_ms: 2000 }] },
      ],
      captions: {
        burn_in: true,
        cues: [
          { start_ms: 0, end_ms: 1500, text: "A" },
          { start_ms: 1000, end_ms: 2000, text: "Overlap" },
        ],
      },
    };

    expect(speechTracks(tl).map((tr) => tr.id)).toEqual(["main", "voice"]);
    expect(defaultSpeechTrack(tl, media)?.id).toBe("voice");
    expect(validCuesForPauses(tl.captions!.cues)).toBe(false);
    expect(planPauseCut(tl, "voice", media, { minPauseMs: 800, padMs: 100 })).toBeNull();
  });
});
