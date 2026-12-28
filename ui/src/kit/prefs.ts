import { onNetworkChange } from "@/engine/network";
import { servers, windowComputer } from "@/engine/servers";
import { type Theme, themeFor, withTheme } from "./appearance";
import { watchFrame } from "./frame";
import { store } from "./store";
import { type Palette, paletteKeys, themeOverrides, tones, validColor, validPalette } from "./palette";
import { paletteFiles, watchPalettes } from "./palette-files";

declare global {
  interface Window {
    __CHAUSAR_GRAPHICS_RECOVERY__?: boolean;
  }
}

// Native launch state only. Never persist a temporary override in the owner's preferences.
export const graphicsRecovery = () =>
  typeof window !== "undefined" && window.__CHAUSAR_GRAPHICS_RECOVERY__ === true;

/** How this device likes to see Chausar. Never sent to the engine. */
export type Prefs = {
  palette?: Palette | null;
  /** Optional colour for the main Chausar mark, kept on this device. */
  logoColor?: string | null;
  chatBackground?: string | null;
  bubbleStyle: "filled" | "outline" | "plain";
  theme: Theme;
  /** Desktop choices made for one computer. `theme` covers the rest. */
  themes?: Record<string, Theme>;
  language: "en" | "hi";
  textScale: number;
  /** The fonts Chausar ships, or the ones this computer already uses. */
  font: "chausar" | "system";
  /** Stops movement here too. The computer's own reduced motion setting applies either way. */
  reduceMotion: boolean;
  /** Show opening motion while Chausar starts. Stops automatically when reduced motion is on. */
  startupAnimation: boolean;
  sidebar: "open" | "rail";
  sidebarWidth: number;
  /** Enter sends, or Enter makes a new line and Cmd+Enter sends. */
  enterSends: boolean;
  /** Display only. No tool names or filter history are persisted. */
  showToolNames: boolean;
  /** Tell this computer when something needs an answer and Chausar is not in front. */
  desktopNotices: boolean;
  noticePreviews: boolean;
  noticesMutedUntil: number;
  /** Areas kept in the sidebar even when empty. */
  pinned: string[];
  panelWidth: number;
  listWidth: number;
  /** Server origins opened before connecting an AI. Earlier entries are workspace IDs. */
  lookedAround: string[];
  /** When Home was last looked at, per workspace: what "finished since you left" counts from. */
  seen: Record<string, number>;
  shortcuts: Record<string, string>;
};

export const prefs = store<Prefs>("chausar.prefs", {
  theme: "system",
  bubbleStyle: "filled",
  language: "en",
  textScale: 1,
  font: "chausar",
  reduceMotion: false,
  startupAnimation: true,
  sidebar: "open",
  sidebarWidth: 224,
  enterSends: true,
  showToolNames: false,
  desktopNotices: false,
  noticePreviews: false,
  noticesMutedUntil: 0,
  pinned: [],
  panelWidth: 440,
  listWidth: 256,
  lookedAround: [],
  seen: {},
  shortcuts: {},
});

const dark = () => window.matchMedia("(prefers-color-scheme: dark)");

/** Light, dark or the computer's own, for the computer this window shows. */
export const chooseTheme = (theme: Theme) => prefs.set((p) => withTheme(p, theme));

export function applyPrefs() {
  const p = prefs.get();
  const root = document.documentElement;
  const theme = themeFor(p);
  root.dataset.theme = theme === "system" ? (dark().matches ? "dark" : "light") : theme;
  const saved = validPalette(p.palette) ? p.palette : undefined;
  const selected = saved?.id ? paletteFiles.get().palettes.find((item) => item.id === saved.id) : saved;
  const values = themeOverrides(selected, root.dataset.theme === "dark", p.chatBackground);
  if (validColor(p.logoColor)) {
    const colors = {
      ...selected,
      accent: p.logoColor,
      ...(validColor(p.chatBackground) ? { chatBackground: p.chatBackground } : {}),
    };
    root.style.setProperty("--logo-color", tones(colors, root.dataset.theme === "dark")["--accent-text"]);
  } else root.style.removeProperty("--logo-color");
  if (p.bubbleStyle === "outline" || p.bubbleStyle === "plain") root.dataset.bubbles = p.bubbleStyle;
  else delete root.dataset.bubbles;
  for (const key of paletteKeys) {
    const value = values[key];
    if (value) root.style.setProperty(key, value);
    else root.style.removeProperty(key);
  }
  root.lang = p.language;
  root.style.setProperty("--text-scale", String(p.textScale));
  if (p.font === "system") root.dataset.font = "system";
  else delete root.dataset.font;
  if (p.reduceMotion === true || graphicsRecovery()) root.dataset.motion = "reduced";
  else delete root.dataset.motion;
  if (p.startupAnimation === false) root.dataset.startupAnimation = "off";
  else delete root.dataset.startupAnimation;
}
export function watchPrefs() {
  const frame = watchFrame(() => themeFor(prefs.get()));
  const apply = () => {
    applyPrefs();
    frame();
  };
  apply();
  prefs.subscribe(apply);
  // Another computer in this window may have another appearance.
  servers.subscribe(apply);
  windowComputer.subscribe(apply);
  onNetworkChange(apply);
  watchPalettes(() => !!prefs.get().palette?.id, applyPrefs);
  dark().addEventListener("change", applyPrefs);
}
