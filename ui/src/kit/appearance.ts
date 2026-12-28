/**
 * The desktop app keeps light or dark separately for each computer it connects to. A browser already
 * does, because each engine's page has storage of its own.
 *
 * ui/index.html repeats this before the first paint.
 */
import { currentServer, servers } from "@/engine/servers";

export type Theme = "system" | "light" | "dark";
type Saved = { theme: Theme; themes?: Record<string, Theme> };

const isTheme = (value: unknown): value is Theme =>
  value === "system" || value === "light" || value === "dark";

/** A fixed word or an address, never a key. Nothing when this window has no choice of its own. */
export function appearanceKey(): string | null {
  const shell = window.__CHAUSAR__;
  const server = shell && currentServer(servers.get());
  if (!server) return null;
  // This computer's engine can come back on another port.
  const own =
    shell.platform === "desktop" &&
    server.token === shell.token &&
    URL.canParse(shell.url) &&
    server.url === new URL(shell.url).origin;
  return own ? "this-computer" : server.url;
}

/** A computer without a choice keeps the one made before choices were separate. */
export function themeFor(saved: Saved): Theme {
  const key = appearanceKey();
  const own = key ? saved.themes?.[key] : undefined;
  if (isTheme(own)) return own;
  return isTheme(saved.theme) ? saved.theme : "system";
}

export function withTheme<T extends Saved>(saved: T, theme: Theme): T {
  const key = appearanceKey();
  return key ? { ...saved, themes: { ...saved.themes, [key]: theme } } : { ...saved, theme };
}
