import type { Cue, CaptionStyle } from "@/contracts";
import type { Edit } from "./video-time";
import { t } from "@/i18n";
import { MAX_LINES, MAX_TEXT, stamp } from "./word-sequence";

export type CaptionLine = { start: string; end: string; text: string };
export const seconds = (ms: number) => String(ms / 1000);
export function millis(value: string) {
  return /^\d{1,7}([.,]\d{1,3})?$/.test(value) ? Math.round(Number(value.replace(",", ".")) * 1000) : NaN;
}

export function line(cue: Cue): CaptionLine {
  return { start: seconds(cue.start_ms), end: seconds(cue.end_ms), text: cue.text };
}

export function startingLine(at: number, total: number) {
  const from = at >= total - 100 ? Math.max(0, total - 2000) : at;
  return line({ start_ms: from, end_ms: Math.min(from + 2000, total), text: "" });
}

export function checkLines(lines: CaptionLine[], total: number) {
  const cues: Cue[] = [];
  for (const [index, l] of lines.entries()) {
    const start = millis(l.start),
      end = millis(l.end);
    let reason = "";
    if (!Number.isFinite(start) || !Number.isFinite(end))
      reason = t("Use seconds with up to three decimal places.");
    else if (start >= end || end > total)
      reason = t("End after the start, within {time}.", { time: stamp(total) });
    else if (start < (cues.at(-1)?.end_ms ?? 0)) reason = t("This line overlaps the previous one.");
    else if (!l.text.trim()) reason = t("Write a caption or remove this line.");
    else if (l.text.length > MAX_TEXT || l.text.includes("\u0000") || /-->|\n\s*\n/.test(l.text))
      reason = t("Use up to 320 characters without blank lines or timing arrows.");
    if (reason) return { cues, error: { index, reason } };
    cues.push({ start_ms: start, end_ms: end, text: l.text });
  }
  return { cues };
}

// In a gap add up to two seconds. Inside a line, split its time and
// keep all the original words in the first half. Never shift the footage.
export function insertion(cues: Cue[], at: number, total: number) {
  if (cues.length >= MAX_LINES || at >= total || at < 0) return null;
  const i = cues.findIndex((q) => q.end_ms > at);
  const next = i < 0 ? undefined : cues[i];
  const index = next ? i : cues.length;
  if (next && at >= next.start_ms) {
    if (at - next.start_ms < 100 || next.end_ms - at < 100) return null;
    return { index: index + 1, split: true, entry: line({ start_ms: at, end_ms: next.end_ms, text: "" }) };
  }
  const end = Math.min(total, next?.start_ms ?? total, at + 2000);
  if (end - at < 100) return null;
  return { index, split: false, entry: line({ start_ms: at, end_ms: end, text: "" }) };
}

/** Copyable fallback when a co-editor wins the save. Keep even lines with incomplete timing. */
export function copyForRecovery(lines: CaptionLine[]) {
  const timing = (s: string) => {
    const ms = millis(s);
    if (!Number.isFinite(ms)) return s;
    const h = Math.floor(ms / 3600000);
    return String(h).padStart(2, "0") + ":" + stamp(ms % 3600000);
  };
  return lines.map((l) => timing(l.start) + " --> " + timing(l.end) + "\n" + l.text).join("\n\n");
}

// A single unsaved text layer uses the same native renderer as an exported
// caption. Keep in step with CaptionStyle.layout and the pixel comparison.
export function captionProof(q: Cue, style: CaptionStyle, id: string): Edit {
  const bold = style.look === "bold";
  const brand = style.look === "brand";
  const position = style.position ?? (bold ? "middle" : "bottom");
  const top = position === "top";
  const middle = position === "middle";
  return {
    edit: "add",
    kind: "text",
    track_id: id,
    clip: {
      id,
      text: q.text,
      start_ms: q.start_ms,
      duration_ms: q.end_ms - q.start_ms,
      rect: { x: 0.08, y: top ? 0.08 : middle ? 0.4 : 0.68, w: 0.84, h: top ? 0.18 : middle ? 0.2 : 0.16 },
      style: {
        font: style.font ?? "brand.body",
        size: style.size ?? (bold ? 76 : 54),
        weight: bold ? 800 : 600,
        align: "centre",
        valign: top ? "top" : middle ? "middle" : "bottom",
        uppercase: bold || !!style.uppercase,
        line_height: 1.2,
        colour: brand ? "brand.background" : "#FFFFFF",
        ...(brand || style.look === "boxed"
          ? { background: brand ? "brand.primary" : "#000000B3", padding: 18, radius: 14 }
          : { stroke: "#000000", stroke_width: 7, shadow: true }),
      },
    },
  };
}
