import type { Asset, Clip, Cue } from "@/contracts";
import { finish, type Timeline, type Track } from "./video-time";
import { stamp } from "./word-sequence";

export type ReviewLine = Cue &
  ({ kind: "caption"; index: number } | { kind: "title"; clip: Clip; track: Track });

/** Keep the editor identity even when two lines have identical text or overlap. */
export function reviewLines(tl: Timeline, media: Map<string, Asset>): ReviewLine[] {
  const lines: ReviewLine[] = (tl.captions?.cues ?? []).map((q, index) => ({ ...q, kind: "caption", index }));
  for (const track of tl.tracks) {
    if (track.kind !== "text") continue;
    for (const clip of track.clips) {
      if (!clip.text?.trim()) continue;
      lines.push({
        kind: "title",
        track,
        clip,
        text: clip.text,
        start_ms: clip.start_ms ?? 0,
        end_ms: finish(clip, media),
      });
    }
  }
  return lines.sort((a, b) => a.start_ms - b.start_ms);
}

export function linesAt(lines: ReviewLine[], at: number) {
  return lines.filter((q) => q.start_ms <= at && at < q.end_ms);
}

// Land inside short lines, not on a frame boundary. Include removed and retimed
// numbers from the older cut so they don't disappear from the comparison.
export function reviewStops(lines: ReviewLine[], total: number) {
  const valid = lines.filter((q) => q.start_ms >= 0 && q.start_ms < total && q.end_ms > q.start_ms);
  const inside = (q: Cue) => Math.floor((q.start_ms + Math.min(total, q.end_ms)) / 2);
  const numbers = valid.filter((q) => /\p{Nd}/u.test(q.text)).map(inside);
  // An opening title can span the whole video. Its midpoint may already
  // be several captions too late for the first words.
  const opening = valid[0];
  const first = opening ? inside(opening) : undefined;
  const skipped =
    opening?.kind === "title" && first != null
      ? valid.find((line) => line.kind === "caption" && line.end_ms <= first)
      : undefined;
  return {
    first: skipped ? inside(skipped) : first,
    numbers: [...new Set(numbers)].sort((a, b) => a - b),
    ending: Math.max(0, total - 1),
  };
}

/** Compare against the actual UTF-8 sidecar, including timing and escaping.
 * A loose speech import would silently strip markup and merge lines. */
export function matchesSidecar(cues: Cue[], file: string) {
  const time = (ms: number) =>
    String(Math.floor(ms / 3600000)).padStart(2, "0") + ":" + stamp(ms % 3600000).replace(".", ",");
  return (
    cues.length > 0 &&
    cues.every(
      (q) =>
        Number.isSafeInteger(q.start_ms) &&
        Number.isSafeInteger(q.end_ms) &&
        q.start_ms >= 0 &&
        q.end_ms > q.start_ms,
    ) &&
    file ===
      cues
        .map((q, i) => {
          const text = q.text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
          return `${i + 1}\n${time(q.start_ms)} --> ${time(q.end_ms)}\n${text}\n`;
        })
        .join("\n")
  );
}
