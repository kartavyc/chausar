// The same allowlist is used by the desktop themes folder (palettes.rs).
export const optionalColors = ["surface", "background", "text", "chat", "chatBackground"] as const;
type Colors = { accent: string } & Partial<Record<(typeof optionalColors)[number], string>>;
export type Palette = Colors & { name: string; id?: string };
export const palettePattern = /^#[0-9a-f]{6}$/i;
export function validColor(v: unknown): v is string {
  return typeof v === "string" && palettePattern.test(v);
}
export function validPalette(v: unknown): v is Palette {
  if (typeof v !== "object" || v === null) return false;
  const palette = v as Palette;
  const { name, accent, id } = palette;
  return (
    typeof name === "string" &&
    !!name.trim() &&
    [...name].length <= 64 &&
    !/[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(name) &&
    validColor(accent) &&
    optionalColors.every((key) => palette[key] === undefined || validColor(palette[key])) &&
    (id === undefined || (typeof id === "string" && /^[\w. -]{1,96}$/.test(id)))
  );
}
// Never copy IDs, styles, arbitrary keys or other device settings into a portable file.
export function paletteColors(value: Colors): Colors {
  const colors: Colors = { accent: value.accent };
  for (const key of optionalColors) if (value[key] !== undefined) colors[key] = value[key];
  return colors;
}
export function encodePalette(value: Palette) {
  if (!validPalette(value)) throw new Error("Invalid palette");
  return JSON.stringify({ name: value.name, colors: paletteColors(value) }, null, 2);
}
export function decodePalette(json: string): Palette | undefined {
  try {
    const { name, colors } = JSON.parse(json.replace(/^\uFEFF/, ""));
    const result = { name, ...paletteColors(colors) };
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
  "--surface",
  "--bg",
  "--fg",
  "--fg2",
  "--mute",
  "--dim",
  "--chat",
  "--chat-background",
] as const;
type Theme = Partial<Record<(typeof paletteKeys)[number], string>>;

// The same file works in both modes. Keep the fixed warning, error, link and
// secondary text readable by moving only unsafe backgrounds toward the page.
function ground(value: string, dark: boolean) {
  if (!validColor(value)) throw new Error("Invalid colour");
  const fixed = dark
    ? ["#e5a54b", "#f97066", "#5fcf94", "#9aa0a6"]
    : ["#b45309", "#b42318", "#0b7a45", "#5c6168"];
  // Reflect lightness for the opposite mode, preserving the channel differences
  // so pale tints keep their hue instead of all converging on the same grey.
  const channels = rgb(value);
  const offset = 255 - Math.max(...channels) - Math.min(...channels);
  if (dark ? offset < 0 : offset > 0) {
    value = "#" + channels.map((c) => (c + offset).toString(16).padStart(2, "0")).join("");
  }
  return readable(value, fixed, dark ? "#16181b" : white, 4.5);
}

export function tones(input: string | Colors, dark: boolean) {
  const colors = typeof input === "string" ? { accent: input } : input;
  const color = colors.accent;
  if (!validColor(color) || (colors.text !== undefined && !validColor(colors.text)))
    throw new Error("Invalid colour");
  const page = colors.surface ? ground(colors.surface, dark) : dark ? "#1d2024" : white;
  const background = colors.background ? ground(colors.background, dark) : dark ? "#16181b" : "#fbfbfa";
  const soft = mix(page, color, dark ? 0.095 : 0.08);
  const accent = readable(color, [ink], white, 5.4);
  const hover = readable(mix(accent, dark ? white : ink, 0.09), [ink], white);
  const select = mix(page, color, dark ? 0.23 : 0.19);
  const chat = colors.chat ? ground(colors.chat, dark) : soft;
  const chatBackground = colors.chatBackground ? ground(colors.chatBackground, dark) : background;
  const over = [page, background, soft, chat, chatBackground, dark ? "#2a2d31" : "#e3e5e8"];
  const toward = dark ? white : ink;
  const text = dark ? "#eceef0" : "#16181b";
  const fg = readable(colors.text ?? text, [...over, select], toward);
  return {
    "--accent": accent,
    "--accent-strong": hover,
    "--accent-ink": ink,
    "--accent-text": readable(color, over, toward),
    "--accent-soft": soft,
    "--accent-line": mix(page, color, dark ? 0.38 : 0.29),
    "--select": select,
    "--surface": page,
    "--bg": background,
    "--fg": fg,
    "--fg2": readable(colors.text ? mix(fg, page, 0.18) : dark ? "#c4c8cc" : "#3d4146", over, toward),
    "--mute": readable(dark ? "#9aa0a6" : "#5c6168", over, toward),
    "--dim": readable(dark ? "#93989f" : "#60656b", over, toward, 4.5),
    "--chat": chat,
    "--chat-background": chatBackground,
  };
}

// Leave unspecified roles to the stylesheet, including on an accent-only file.
export function themeOverrides(
  palette: Palette | undefined,
  dark: boolean,
  chatBackground?: string | null,
): Theme {
  const custom = validColor(chatBackground);
  if (!validPalette(palette)) {
    return custom ? { "--chat-background": ground(chatBackground, dark) } : {};
  }
  const values: Theme = tones(custom ? { ...palette, chatBackground } : palette, dark);
  if (!palette.surface) delete values["--surface"];
  if (!palette.background) delete values["--bg"];
  if (!palette.chat) delete values["--chat"];
  if (!palette.chatBackground && !custom) delete values["--chat-background"];
  if (!palette.text) {
    delete values["--fg"];
    delete values["--fg2"];
    delete values["--mute"];
    delete values["--dim"];
  }
  return values;
}
