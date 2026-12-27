// Only a name and a six-digit colour are accepted. The rest of a palette,
// including contrast variants, is calculated here for Chausar's own surfaces.
export type Palette = { name: string; accent: string; id?: string };
export const palettePattern = /^#[0-9a-f]{6}$/i;
export function validPalette(v: unknown): v is Palette {
  if (typeof v !== "object" || v === null) return false;
  const { name, accent, id } = v as Palette;
  return (
    typeof name === "string" &&
    !!name.trim() &&
    [...name].length <= 64 &&
    !/[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(name) &&
    typeof accent === "string" &&
    palettePattern.test(accent) &&
    (id === undefined || (typeof id === "string" && /^[\w. -]{1,96}$/.test(id)))
  );
}
export function decodePalette(json: string): Palette | undefined {
  try {
    const { name, colors } = JSON.parse(json.replace(/^\uFEFF/, ""));
    const result = { name, accent: colors?.accent };
    if (validPalette(result)) return result;
  } catch {
    /* Not a palette. No file content belongs in diagnostics. */
  }
}
const white = "#ffffff",
  ink = "#0b0d0e";
const rgb = (v: string) => [1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16));
const mix = (a: string, b: string, p: number) => {
  const target = rgb(b);
  return (
    "#" +
    rgb(a)
      .map((v, i) =>
        Math.round(v + (target[i]! - v) * p)
          .toString(16)
          .padStart(2, "0"),
      )
      .join("")
  );
};
function luminance(v: string) {
  const linear = rgb(v)
    .map((c) => c / 255)
    .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return linear[0]! * 0.2126 + linear[1]! * 0.7152 + linear[2]! * 0.0722;
}
export function contrast(a: string, b: string) {
  const x = luminance(a),
    y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
function readable(base: string, over: string[], toward: string, min = 4.6) {
  for (let step = 0; step < 100; step += 2) {
    const tone = mix(base, toward, step / 100);
    if (over.every((c) => contrast(c, tone) >= min)) return tone;
  }
  return toward;
}

export const paletteKeys = [
  "--accent",
  "--accent-strong",
  "--accent-ink",
  "--accent-text",
  "--accent-soft",
  "--accent-line",
  "--select",
] as const;
export function tones(color: string, dark: boolean): Record<(typeof paletteKeys)[number], string> {
  if (!palettePattern.test(color)) throw new Error("Invalid colour");
  const page = dark ? "#17181a" : white;
  const soft = mix(page, color, dark ? 0.095 : 0.08);
  const accent = readable(color, [ink], white, 5.4);
  const hover = readable(mix(accent, dark ? white : ink, 0.09), [ink], white);
  return {
    "--accent": accent,
    "--accent-strong": hover,
    "--accent-ink": ink,
    "--accent-text": readable(color, [page, soft, dark ? "#2a2d31" : "#e3e5e8"], dark ? white : ink),
    "--accent-soft": soft,
    "--accent-line": mix(page, color, dark ? 0.38 : 0.29),
    "--select": mix(page, color, dark ? 0.23 : 0.19),
  };
}
