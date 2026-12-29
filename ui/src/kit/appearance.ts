/**
 * Desktop windows share storage. A browser already has its own storage per engine origin.
 * public/appearance.js also resolves the initial theme before the first paint.
 */
import { currentServer, servers } from "@/engine/servers";
import type { Palette } from "./palette";

/** Device choices, independent of the current server's colours. Old installations
 * followed the interface font for code until a separate choice was made. */
export type Reading = {
  codeFont: "auto" | "chausar" | "system";
  chatSpacing: "compact" | "normal" | "roomy";
  menuAnimation: boolean;
};

export const readingDefaults: Reading = { codeFont: "auto", chatSpacing: "normal", menuAnimation: true };

export function readingFor(saved: Reading): Reading {
  const { codeFont, chatSpacing, menuAnimation } = saved;
  return {
    codeFont: codeFont === "chausar" || codeFont === "system" ? codeFont : "auto",
    chatSpacing: chatSpacing === "compact" || chatSpacing === "roomy" ? chatSpacing : "normal",
    menuAnimation: menuAnimation !== false,
  };
}

export function textScaleFor(value: unknown) {
  return value === 0.93 || value === 1.12 || value === 1.25 ? value : 1;
}

export type Theme = "system" | "light" | "dark";
export type Colors = {
  palette?: Palette | null;
  logoColor?: string | null;
  chatBackground?: string | null;
  bubbleStyle: "filled" | "outline" | "plain";
};
export type Appearance = Colors & {
  theme: Theme;
  themes?: Record<string, Theme>;
  serverColors?: Record<string, Colors>;
};

const isTheme = (value: unknown): value is Theme =>
  value === "system" || value === "light" || value === "dark";

/** null is a browser. A disconnected or blocked desktop window has no writable choice. */
export function appearanceKey(): string | null | undefined {
  const shell = window.__CHAUSAR__;
  if (!shell) return null;
  const server = currentServer(servers.get());
  if (!server || !URL.canParse(server.url)) return;
  const url = new URL(server.url);
  // Never put credentials, paths, fragments or an account identifier into preferences.
  if (url.origin !== server.url || !/^https?:$/.test(url.protocol)) return;
  // This computer's engine can come back on another port.
  const own =
    shell.platform === "desktop" &&
    server.token === shell.token &&
    URL.canParse(shell.url) &&
    server.url === new URL(shell.url).origin;
  return own ? "this-computer" : server.url;
}

/** A computer without a choice keeps the one made before choices were separate. */
export function themeFor(saved: Appearance): Theme {
  const key = appearanceKey();
  if (key === undefined) return "system";
  const own = key ? saved.themes?.[key] : undefined;
  if (isTheme(own)) return own;
  return isTheme(saved.theme) ? saved.theme : "system";
}

export function withTheme<T extends Appearance>(saved: T, theme: Theme): T {
  const key = appearanceKey();
  if (key === undefined) return saved;
  return key ? { ...saved, themes: { ...saved.themes, [key]: theme } } : { ...saved, theme };
}

// Legacy custom colours stay local. A remote computer starts with the brand colours.
const defaults: Colors = { bubbleStyle: "filled" };
export function colorsFor(saved: Appearance): Colors {
  const key = appearanceKey();
  if (key === null || key === "this-computer") return saved;
  return (key && saved.serverColors?.[key]) || defaults;
}

export function withColors<T extends Appearance>(saved: T, change: Partial<Colors>): T {
  const key = appearanceKey();
  if (key === undefined) return saved;
  if (key === null || key === "this-computer") return { ...saved, ...change };
  const colors = { ...defaults, ...saved.serverColors?.[key], ...change };
  return { ...saved, serverColors: { ...saved.serverColors, [key]: colors } };
}
