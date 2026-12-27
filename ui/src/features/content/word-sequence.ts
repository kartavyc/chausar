/** Speech timings stay on the source until the selected passages become a new cut. */
import type { Asset, Clip, Cue } from "@/contracts";

export const MAX_LINES = 6000;
export const MAX_SELECTED = 32;
export const MAX_TEXT = 320;
export const MAX_INPUT = 1024 * 1024;

function time(value: string): number {
  const match = /^(?:(\d{1,3}):)?([0-5]\d):([0-5]\d)[,.](\d{1,3})$/.exec(value);
  if (!match) return NaN;
  return (
    ((Number(match[1] ?? 0) * 60 + Number(match[2])) * 60 + Number(match[3])) * 1000 +
    Number(match[4]!.padEnd(3, "0"))
  );
}

export function stamp(ms: number): string {
  const n = (v: number) => String(Math.floor(v)).padStart(2, "0");
  const h = Math.floor(ms / 3_600_000);
  return (
    (h ? h + ":" : "") +
    n((ms / 60_000) % 60) +
    ":" +
    n((ms / 1000) % 60) +
    "." +
    String(ms % 1000).padStart(3, "0")
  );
}

export function validSpeech(cues: Cue[], duration: number): boolean {
  return (
    Number.isSafeInteger(duration) &&
    cues.length > 0 &&
    cues.length <= MAX_LINES &&
    cues.every(
      ({ start_ms: a, end_ms: b, text }, i) =>
        Number.isSafeInteger(a) &&
        Number.isSafeInteger(b) &&
        a >= (cues[i - 1]?.end_ms ?? 0) &&
        b > a &&
        b <= duration &&
        !!text.trim() &&
        text.length <= MAX_TEXT &&
        !text.includes("-->") &&
        !text.includes("\0"),
    )
  );
}

/** Plain SRT and WebVTT. Reject ambiguous timings rather than silently cutting the wrong speech. */
export function readSpeech(input: string, duration: number): Cue[] | null {
  if (input.length > MAX_INPUT) return null;
  const chunks = input
    .replace(/\r\n?/g, "\n")
    .trim()
    .split(/\n[ \t]*\n+/);
  const cues: Cue[] = [];
  for (const block of chunks) {
    const lines = block.trim().split("\n");
    if (/^(WEBVTT|NOTE|STYLE|REGION)(\s|$)/.test(lines[0]!) && !block.includes("-->")) continue;
    if (!lines[0]?.includes("-->")) lines.shift();
    const times = /^(\S+)[ \t]+-->[ \t]+(\S+)(?:[ \t]+.*)?$/.exec(lines.shift()?.trim() ?? "");
    if (!times || cues.length >= MAX_LINES) return null;
    const text = lines
      .join(" ")
      .replace(/<[^<>\n]{1,200}>/g, "")
      .replace(/\s+/g, " ")
      .trim();
    cues.push({ start_ms: time(times[1]!), end_ms: time(times[2]!), text });
  }
  return validSpeech(cues, duration) ? cues : null;
}

export type FrameShape = "portrait" | "landscape" | "square";

/** Group only directly touching lines, keeping every deliberate gap or change of order as a cut. */
export function sequence(
  asset: Pick<Asset, "id" | "duration_ms">,
  lines: Cue[],
  order: number[],
  shape: FrameShape,
  burn: boolean,
) {
  if (!order.length || order.length > MAX_SELECTED || new Set(order).size !== order.length) return null;
  const chosen = order.map((i) => lines[i]).filter((v): v is Cue => !!v);
  if (
    chosen.length !== order.length ||
    !validSpeech(
      [...chosen].sort((a, b) => a.start_ms - b.start_ms),
      asset.duration_ms ?? 0,
    )
  )
    return null;
  const clips: Clip[] = [];
  let at = 0;
  const cues = chosen.map(({ start_ms, end_ms, text }) => {
    const last = clips.at(-1);
    if (last && last.out_ms === start_ms) last.out_ms = end_ms;
    else
      clips.push({
        id: "cut" + (clips.length + 1),
        asset_id: asset.id,
        start_ms: at,
        in_ms: start_ms,
        out_ms: end_ms,
        fit: "contain_blur",
      });
    const from = at;
    at += end_ms - start_ms;
    return { start_ms: from, end_ms: at, text: text.trim().replace(/\s+/g, " ") };
  });
  return {
    width: shape === "landscape" ? 1920 : 1080,
    height: shape === "portrait" ? 1920 : 1080,
    tracks: [{ id: "main", kind: "video" as const, clips }],
    captions: { cues, burn_in: burn, style: { look: "outline" as const } },
  };
}
