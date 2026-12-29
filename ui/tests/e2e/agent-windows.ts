import type { Page } from "@playwright/test";
import { expect, type Stage } from "./fixtures";

// The real pages, storage, events, permissions and engine stay intact.
// Only the shell's native window activation is simulated.
export async function desktop(page: Page, app: Pick<Stage, "token" | "url">, workspace: string) {
  await page.context().addInitScript(
    ({ url, token, workspace }) => {
      const query = new URLSearchParams(location.search);
      const key = query.get("fixtureWindow");
      const label = key ? "compact-" + key : query.has("compact") ? "compact" : "main";
      sessionStorage.setItem(
        "chausar.window-workspace." + new URL(url).host,
        query.get("fixtureWorkspace") ?? workspace,
      );
      const events = new Map<string, Set<() => void>>();
      const channel = new BroadcastChannel("test-window");
      const fire = (event: string) => events.get(event)?.forEach((fn) => fn());
      channel.onmessage = (e) => {
        if (e.data === label) fire("dock-shown");
      };
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label }) },
          window: {
            getCurrentWindow: () => ({
              label,
              onCloseRequested: async (handle: (event: Event) => void) => {
                window.addEventListener("fixture.close-request", handle);
                return () => window.removeEventListener("fixture.close-request", handle);
              },
            }),
          },
          core: {
            invoke: async (name: string, args: { action: string; key?: string }) => {
              if (name !== "agent_dock") return;
              if (args.action === "open" && args.key) {
                sessionStorage.setItem("fixture.open", args.key);
                channel.postMessage("compact-" + args.key);
              }
              if (args.action === "close") sessionStorage.setItem("fixture.closed", label);
              if (args.action === "hide") fire("dock-hidden");
            },
          },
          event: {
            listen: async (name: string, cb: () => void, options?: { target?: string }) => {
              if (options?.target && options.target !== label) return () => {};
              const listeners = events.get(name) ?? new Set();
              listeners.add(cb);
              events.set(name, listeners);
              return () => listeners.delete(cb);
            },
          },
        },
      });
    },
    { url: app.url, token: app.token, workspace },
  );
}
export const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
export const editor = (page: Page) => page.locator("textarea[data-message]");
export async function openChat(page: Page, agentName?: string) {
  await page.evaluate(() => sessionStorage.removeItem("fixture.open"));
  await button(page, agentName ? "Arrange " + agentName : "More for this conversation").click();
  await page.getByRole("menuitem", { name: "Open in agent window" }).click();
  await expect
    .poll(() => page.evaluate(() => sessionStorage.getItem("fixture.open")))
    .toMatch(/^[a-f0-9]{64}$/);
  return page.evaluate(() => sessionStorage.getItem("fixture.open")!);
}
export async function loadAgent(page: Page, dock: Page, workspace?: string) {
  const key = await page.evaluate(() => sessionStorage.getItem("fixture.open")!);
  const query = new URLSearchParams({ compact: "1", fixtureWindow: key });
  if (workspace) query.set("fixtureWorkspace", workspace);
  await dock.goto(new URL("/?" + query, page.url()).href);
}
export async function agent(app: Stage, ws: string, name: string) {
  return ((await app.call("agents.create", { name }, ws)) as { id: string }).id;
}
export async function chat(app: Stage, ws: string, agent: string, title: string) {
  return ((await app.call("conversations.create", { agent_ids: [agent], title }, ws)) as { id: string }).id;
}
