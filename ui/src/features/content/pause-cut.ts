/**
 * Find long silent pauses between timed captions on a speech-carrying track and build an atomic
 * timeline update that cuts the chosen pauses while keeping remaining clips and captions aligned.
 */
import type { Asset, Clip, Cue } from "@/contracts";
import { type Timeline, type Track, finish, length } from "./video-time";

export const DEFAULT_MIN_PAUSE_MS = 800;
export const MIN_PAUSE_MS = 300;
export const MAX_PAUSE_MS = 5000;
export const DEFAULT_PAD_MS = 120;
export const MIN_PAD_MS = 0;
export const MAX_PAD_MS = 400;
export const MIN_CUT_MS = 100;

export type PauseKind = "leading" | "between" | "trailing";
export type PauseBlockReason = "transition" | "overlap";

export type PauseOptions = {
  minPauseMs: number;
  padMs: number;
};

export type PauseCandidate = {
  id: string;
  kind: PauseKind;
  gap_start_ms: number;
  gap_end_ms: number;
  cut_start_ms: number;
  cut_end_ms: number;
  saved_ms: number;
  before_text?: string;
  after_text?: string;
  blocked?: PauseBlockReason;
};

export type PauseCaptionChange = {
  line: number;
  before: Cue;
  after: Cue;
};

export type PausePlan = {
  trackId: string;
  beforeMs: number;
  afterMs: number;
  trackBeforeMs: number;
  trackAfterMs: number;
  savedMs: number;
  pauses: PauseCandidate[];
  cuts: PauseCandidate[];
  nextTracks: Track[];
  nextCues: Cue[];
  captionChanges: PauseCaptionChange[];
  hasOtherTracks: boolean;
};

export function speechTracks(tl: Timeline): Track[] {
  return tl.tracks.filter((tr) => ["video", "voiceover", "audio"].includes(tr.kind) && tr.clips.length > 0);
}

export function defaultSpeechTrack(tl: Timeline, media: Map<string, Asset>): Track | undefined {
  const tracks = speechTracks(tl);
  if (!tracks.length) return undefined;
  const videoWithAudio = tracks.find(
    (tr) =>
      tr.kind === "video" &&
      tr.clips.some((c) => {
        const asset = media.get(c.asset_id ?? "");
        return asset?.kind === "video" && asset.meta.has_audio !== false;
      }),
  );
  if (videoWithAudio) return videoWithAudio;
  const voice = tracks.find((tr) => tr.kind === "voiceover");
  if (voice) return voice;
  return tracks[0];
}

export function validCuesForPauses(cues: readonly Cue[]): boolean {
  return (
    cues.length > 0 &&
    cues.every(
      (q, i) =>
        Number.isSafeInteger(q.start_ms) &&
        Number.isSafeInteger(q.end_ms) &&
        q.start_ms >= (cues[i - 1]?.end_ms ?? 0) &&
        q.end_ms > q.start_ms,
    )
  );
}

function clampOptions({ minPauseMs, padMs }: PauseOptions): PauseOptions {
  return {
    minPauseMs: Math.round(Math.max(MIN_PAUSE_MS, Math.min(MAX_PAUSE_MS, minPauseMs))),
    padMs: Math.round(Math.max(MIN_PAD_MS, Math.min(MAX_PAD_MS, padMs))),
  };
}

function blockedReason(
  track: Track,
  media: Map<string, Asset>,
  cutStart: number,
  cutEnd: number,
): PauseBlockReason | undefined {
  const spans = track.clips
    .map((clip) => ({
      clip,
      start: clip.start_ms ?? 0,
      end: finish(clip, media),
    }))
    .sort((a, b) => a.start - b.start);

  for (const span of spans) {
    const ms = span.clip.transition?.ms ?? 0;
    if (ms > 0 && span.start < cutEnd && span.start + ms > cutStart) {
      return "transition";
    }
  }
  for (let i = 1; i < spans.length; i++) {
    const prev = spans[i - 1]!;
    const curr = spans[i]!;
    if (curr.start < prev.end) {
      const overlapStart = curr.start;
      const overlapEnd = Math.min(prev.end, curr.end);
      if (overlapStart < cutEnd && overlapEnd > cutStart) {
        return curr.clip.transition ? "transition" : "overlap";
      }
    }
  }
  return undefined;
}

function affectsTrack(track: Track, media: Map<string, Asset>, cutStart: number, cutEnd: number): boolean {
  return track.clips.some((c) => {
    const start = c.start_ms ?? 0;
    const end = finish(c, media);
    // Either intersects this clip or shifts a later clip earlier.
    return end > cutStart && (start < cutEnd || start >= cutEnd);
  });
}

export function findPauses(
  tl: Timeline,
  trackId: string,
  media: Map<string, Asset>,
  rawOptions: PauseOptions,
): PauseCandidate[] {
  const track = tl.tracks.find((tr) => tr.id === trackId);
  const cues = tl.captions?.cues ?? [];
  if (!track || !track.clips.length || !validCuesForPauses(cues)) return [];

  const { minPauseMs, padMs } = clampOptions(rawOptions);
  const trackEnd = Math.max(0, ...track.clips.map((c) => finish(c, media)));
  if (trackEnd <= 0) return [];

  const gaps: {
    kind: PauseKind;
    start: number;
    end: number;
    before?: string;
    after?: string;
  }[] = [];

  const first = cues[0]!;
  if (first.start_ms > 0) {
    gaps.push({
      kind: "leading",
      start: 0,
      end: Math.min(first.start_ms, trackEnd),
      after: first.text,
    });
  }

  for (let i = 0; i < cues.length - 1; i++) {
    const curr = cues[i]!;
    const next = cues[i + 1]!;
    const gapStart = Math.min(curr.end_ms, trackEnd);
    const gapEnd = Math.min(next.start_ms, trackEnd);
    if (gapEnd > gapStart) {
      gaps.push({
        kind: "between",
        start: gapStart,
        end: gapEnd,
        before: curr.text,
        after: next.text,
      });
    }
  }

  const last = cues.at(-1)!;
  if (last.end_ms < trackEnd) {
    gaps.push({
      kind: "trailing",
      start: last.end_ms,
      end: trackEnd,
      before: last.text,
    });
  }

  const out: PauseCandidate[] = [];
  for (const gap of gaps) {
    if (gap.end - gap.start < minPauseMs) continue;
    const cutStart = gap.kind === "leading" ? gap.start : gap.start + padMs;
    const cutEnd = gap.kind === "trailing" ? gap.end : gap.end - padMs;
    const saved = cutEnd - cutStart;
    if (saved < MIN_CUT_MS) continue;
    if (!affectsTrack(track, media, cutStart, cutEnd)) continue;
    const blocked = blockedReason(track, media, cutStart, cutEnd);
    out.push({
      id: `${gap.kind}:${gap.start}:${gap.end}`,
      kind: gap.kind,
      gap_start_ms: gap.start,
      gap_end_ms: gap.end,
      cut_start_ms: cutStart,
      cut_end_ms: cutEnd,
      saved_ms: saved,
      ...(gap.before ? { before_text: gap.before } : {}),
      ...(gap.after ? { after_text: gap.after } : {}),
      ...(blocked ? { blocked } : {}),
    });
  }
  return out;
}

function subtractCuts(
  start: number,
  end: number,
  cuts: readonly PauseCandidate[],
): { start: number; end: number }[] {
  let cursor = start;
  const kept: { start: number; end: number }[] = [];
  for (const cut of cuts) {
    if (cut.cut_end_ms <= cursor) continue;
    if (cut.cut_start_ms >= end) break;
    if (cut.cut_start_ms > cursor) kept.push({ start: cursor, end: cut.cut_start_ms });
    cursor = Math.max(cursor, cut.cut_end_ms);
  }
  if (cursor < end) kept.push({ start: cursor, end });
  return kept;
}

function shiftBefore(ms: number, cuts: readonly PauseCandidate[]): number {
  let removed = 0;
  for (const cut of cuts) {
    if (ms <= cut.cut_start_ms) break;
    removed += Math.min(ms, cut.cut_end_ms) - cut.cut_start_ms;
  }
  return removed;
}

function nextClipId(base: string, used: Set<string>): string {
  let n = 2;
  let candidate = `${base}-p${n}`;
  while (used.has(candidate)) {
    n++;
    candidate = `${base}-p${n}`;
  }
  used.add(candidate);
  return candidate;
}

export function planPauseCut(
  tl: Timeline,
  trackId: string,
  media: Map<string, Asset>,
  options: PauseOptions,
  keptIds: ReadonlySet<string> = new Set(),
): PausePlan | null {
  const track = tl.tracks.find((tr) => tr.id === trackId);
  const cues = tl.captions?.cues ?? [];
  if (!track || !track.clips.length || !validCuesForPauses(cues)) return null;

  const pauses = findPauses(tl, trackId, media, options);
  const cuts = pauses.filter((p) => !p.blocked && !keptIds.has(p.id));
  const trackBeforeMs = Math.max(0, ...track.clips.map((c) => finish(c, media)));
  const beforeClipsMs = Math.max(0, ...tl.tracks.flatMap((tr) => tr.clips.map((c) => finish(c, media))));
  const beforeMs = Math.max(beforeClipsMs, ...cues.map((q) => q.end_ms));
  const hasOtherTracks = tl.tracks.some((tr) => tr.id !== trackId && tr.clips.length > 0);

  if (!cuts.length) {
    return {
      trackId,
      beforeMs,
      afterMs: beforeMs,
      trackBeforeMs,
      trackAfterMs: trackBeforeMs,
      savedMs: 0,
      pauses,
      cuts: [],
      nextTracks: tl.tracks,
      nextCues: cues,
      captionChanges: [],
      hasOtherTracks,
    };
  }

  const usedIds = new Set<string>();
  for (const tr of tl.tracks) {
    for (const c of tr.clips) {
      if (c.id) usedIds.add(c.id);
    }
  }

  const nextTrackClips: Clip[] = [];
  for (const clip of track.clips) {
    const clipStart = clip.start_ms ?? 0;
    const clipLen = length(clip, media);
    const clipEnd = clipStart + clipLen;
    const segments = subtractCuts(clipStart, clipEnd, cuts);
    let pieceIndex = 0;

    for (const seg of segments) {
      const segLen = seg.end - seg.start;
      if (segLen <= 0) continue;
      const newStart = seg.start - shiftBefore(seg.start, cuts);
      const cutLeft = seg.start > clipStart;
      const cutRight = seg.end < clipEnd;
      const baseId = clip.id || "cut";
      const id = pieceIndex === 0 ? baseId : nextClipId(baseId, usedIds);
      usedIds.add(id);

      let piece: Clip;
      if (clip.duration_ms != null) {
        piece = {
          ...clip,
          id,
          start_ms: newStart,
          duration_ms: segLen,
        };
      } else {
        const speed = Math.max(0.25, Math.min(4, clip.speed ?? 1));
        const baseIn = clip.in_ms ?? 0;
        const origOut =
          clip.out_ms ?? media.get(clip.asset_id ?? "")?.duration_ms ?? baseIn + Math.round(clipLen * speed);
        const newIn = cutLeft ? baseIn + Math.round((seg.start - clipStart) * speed) : baseIn;
        const newOut = cutRight
          ? Math.min(origOut, baseIn + Math.round((seg.end - clipStart) * speed))
          : origOut;
        if (newOut <= newIn) continue;
        piece = {
          ...clip,
          id,
          start_ms: newStart,
          in_ms: newIn,
          out_ms: newOut,
        };
      }

      if (cutLeft || newStart === 0) {
        piece.transition = null;
      }
      if (cutLeft) {
        piece.fade_in_ms = 0;
      }
      if (cutRight) {
        piece.fade_out_ms = 0;
      }
      nextTrackClips.push(piece);
      pieceIndex++;
    }
  }

  if (!nextTrackClips.length) return null;

  const nextTracks = tl.tracks.map((tr) => (tr.id === trackId ? { ...tr, clips: nextTrackClips } : tr));

  const captionChanges: PauseCaptionChange[] = [];
  const nextCues = cues.map((cue, index) => {
    const delta = shiftBefore(cue.start_ms, cuts);
    const after: Cue = {
      start_ms: cue.start_ms - delta,
      end_ms: cue.end_ms - delta,
      text: cue.text,
    };
    if (after.start_ms !== cue.start_ms || after.end_ms !== cue.end_ms) {
      captionChanges.push({ line: index + 1, before: cue, after });
    }
    return after;
  });

  const trackAfterMs = Math.max(0, ...nextTrackClips.map((c) => finish(c, media)));
  const afterClipsMs = Math.max(0, ...nextTracks.flatMap((tr) => tr.clips.map((c) => finish(c, media))));
  const afterMs = Math.max(afterClipsMs, ...nextCues.map((q) => q.end_ms));
  const savedMs = cuts.reduce((sum, c) => sum + c.saved_ms, 0);

  return {
    trackId,
    beforeMs,
    afterMs,
    trackBeforeMs,
    trackAfterMs,
    savedMs,
    pauses,
    cuts,
    nextTracks,
    nextCues,
    captionChanges,
    hasOtherTracks,
  };
}

export function applyPausePlan(tl: Timeline, plan: PausePlan): Timeline {
  return {
    ...tl,
    tracks: plan.nextTracks,
    captions: tl.captions ? { ...tl.captions, cues: plan.nextCues } : tl.captions,
  };
}
