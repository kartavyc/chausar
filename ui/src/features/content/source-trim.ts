import type { Clip } from "@/contracts";
import { millis } from "./caption-edit";
import type { Edit, Track } from "./video-time";

// Timeline time changes at playback speed. The trim operation takes absolute
// offsets into the unmodified asset, including after a split or an earlier trim.
export function sourceAt(c: Clip, offset: number) {
  return (c.in_ms ?? 0) + Math.round(offset * Math.fround(c.speed ?? 1));
}

export function sourceTrim(
  c: Clip,
  track: Track,
  duration: number,
  sourceMs: number,
  from: string,
  to: string,
  ripple: boolean,
) {
  const start = millis(from);
  const end = millis(to);
  if (!c.id || c.duration_ms != null || !(start >= 0 && start < end && end <= sourceMs)) return null;
  const length = Math.round((end - start) / Math.fround(c.speed ?? 1));
  if (length < 1 || length < (c.transition?.ms ?? 0)) return null;
  const delta = length - duration;
  const edits: Edit[] = [{ edit: "trim", clip_id: c.id, in_ms: start, out_ms: end }];
  const next = track.clips.filter((other) => other.id !== c.id && (other.start_ms ?? 0) >= (c.start_ms ?? 0));
  // Never guess which overlapping layers should follow a cut.
  const movable =
    !!delta &&
    !!next.length &&
    next.every((other) => other.id && (other.start_ms ?? 0) >= (c.start_ms ?? 0) + duration);
  if (ripple && movable) {
    for (const other of next)
      edits.push({ edit: "move", clip_id: other.id!, start_ms: (other.start_ms ?? 0) + delta });
  }
  const changed = start !== (c.in_ms ?? 0) || end !== (c.out_ms ?? sourceMs);
  return { length, changed, movable, edits };
}
