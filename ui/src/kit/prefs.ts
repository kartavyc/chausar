import { onNetworkChange } from "@/engine/network";
import { servers, windowComputer } from "@/engine/servers";
import {
  type Appearance,
  type Colors,
  type Reading,
  type Theme,
  colorsFor,
  readingDefaults,
  readingFor,
  textScaleFor,
  themeFor,
  withColors,
  withTheme,
} from "./appearance";
import { type Backdrop, watchBackdrop } from "./backdrop";
import { watchFrame } from "./frame";
import { store } from "./store";
import { paletteKeys, themeOverrides, tones, validColor, validPalette } from "./palette";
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
export interface Prefs extends Appearance, Reading {
  language: "en" | "hi";
  textScale: number;
  backdrop: Backdrop;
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
  noticeSound: boolean;
  finishedSound: boolean;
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
}

const defaults: Prefs = {
  ...readingDefaults,
  theme: "system",
  bubbleStyle: "filled",
  language: "en",
  textScale: 1,
  backdrop: "solid",
  font: "chausar",
  reduceMotion: false,
  startupAnimation: true,
  sidebar: "open",
  sidebarWidth: 224,
  enterSends: true,
  showToolNames: false,
  desktopNotices: false,
  noticePreviews: false,
  noticeSound: false,
  finishedSound: false,
  noticesMutedUntil: 0,
  pinned: [],
  panelWidth: 440,
  listWidth: 256,
  lookedAround: [],
  seen: {},
  shortcuts: {},
};
export const prefs = store("chausar.prefs", defaults, { refresh: true });

const dark = () => window.matchMedia("(prefers-color-scheme: dark)");

/** Light, dark or the computer's own, for the computer this window shows. */
export const chooseTheme = (theme: Theme) => prefs.set((p) => withTheme(p, theme));

export const chooseColors = (change: Partial<Colors>) => prefs.set((p) => withColors(p, change));

export function applyPrefs() {
  const p = prefs.get();
  const root = document.documentElement;
  const theme = themeFor(p);
  root.dataset.theme = theme === "system" ? (dark().matches ? "dark" : "light") : theme;
  const colors = colorsFor(p);
  const saved = validPalette(colors.palette) ? colors.palette : undefined;
  const selected = saved?.id ? paletteFiles.get().palettes.find((item) => item.id === saved.id) : saved;
  const values = themeOverrides(selected, root.dataset.theme === "dark", colors.chatBackground);
  if (validColor(colors.logoColor)) {
    const logo = {
      ...selected,
      accent: colors.logoColor,
      ...(validColor(colors.chatBackground) ? { chatBackground: colors.chatBackground } : {}),
    };
    root.style.setProperty("--logo-color", tones(logo, root.dataset.theme === "dark")["--accent-text"]);
  } else root.style.removeProperty("--logo-color");
  if (colors.bubbleStyle === "outline" || colors.bubbleStyle === "plain")
    root.dataset.bubbles = colors.bubbleStyle;
  else delete root.dataset.bubbles;
  for (const key of paletteKeys) {
    const value = values[key];
    if (value) root.style.setProperty(key, value);
    else root.style.removeProperty(key);
  }
  root.lang = p.language === "hi" ? "hi" : "en";
  root.style.setProperty("--text-scale", String(textScaleFor(p.textScale)));
  if (p.font === "system") root.dataset.font = "system";
  else delete root.dataset.font;
  const reading = readingFor(p);
  if (reading.codeFont === "auto") delete root.dataset.codeFont;
  else root.dataset.codeFont = reading.codeFont;
  if (reading.chatSpacing === "normal") delete root.dataset.chatSpacing;
  else root.dataset.chatSpacing = reading.chatSpacing;
  if (reading.menuAnimation) delete root.dataset.menuAnimation;
  else root.dataset.menuAnimation = "off";
  if (p.reduceMotion === true || graphicsRecovery()) root.dataset.motion = "reduced";
  else delete root.dataset.motion;
  if (p.startupAnimation === false) root.dataset.startupAnimation = "off";
  else delete root.dataset.startupAnimation;
}
export function watchPrefs() {
  const backdrop = watchBackdrop(() => prefs.get().backdrop);
  const frame = watchFrame(() => themeFor(prefs.get()));
  const apply = () => {
    applyPrefs();
    frame();
    backdrop();
  };
  apply();
  prefs.subscribe(apply);
  // Another computer in this window may have another appearance.
  servers.subscribe(apply);
  windowComputer.subscribe(apply);
  onNetworkChange(apply);
  watchPalettes(() => !!colorsFor(prefs.get()).palette?.id, applyPrefs);
  dark().addEventListener("change", applyPrefs);
}
