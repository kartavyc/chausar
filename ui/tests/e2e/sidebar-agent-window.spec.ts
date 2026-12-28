import type { Agent } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const words of [
  { language: "en", sidebar: "open", nav: "Main", more: "More", open: "Open in agent window" },
  { language: "hi", sidebar: "rail", nav: "मुख्य", more: "और", open: "एजेंट विंडो में खोलें" },
] as const) {
  test(`sidebar ${words.language} ${words.sidebar} opens the selected agent in its own window`, async ({
    app,
    page,
  }) => {
    const workspace = await app.workspace("Sample paper studio");
    const ira = (await app.call("agents.create", { name: "Ira" }, workspace)) as Agent;
    const nila = (await app.call("agents.create", { name: "Nila" }, workspace)) as Agent;
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript(({ language, sidebar }) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, sidebar }));
      Object.assign(window, {
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label: "main" }) },
          core: {
            invoke: async (name: string, command: { action: string; key?: string }) => {
              if (name === "agent_dock" && command.action === "open" && command.key)
                sessionStorage.setItem("fixture.open", command.key);
            },
          },
        },
      });
    }, words);
    await app.open(page, "/chat/new", workspace);
    const draft = page.locator("[data-chat-main] textarea[data-message]");
    await draft.fill("Sample draft remains here");
    const nav = page.getByRole("navigation", { name: words.nav, exact: true });
    const open = async (agent: Agent) => {
      await page.evaluate(() => sessionStorage.removeItem("fixture.open"));
      await nav.getByRole("button", { name: agent.name, exact: true }).press("Shift+F10");
      await page.getByRole("menuitem", { name: words.more, exact: true }).press("ArrowRight");
      await page.getByRole("menuitem", { name: words.open, exact: true }).press("Enter");
      await expect
        .poll(() => page.evaluate(() => sessionStorage.getItem("fixture.open")))
        .toMatch(/^[a-f0-9]{64}$/);
      const request = await page.evaluate(() => {
        const key = sessionStorage.getItem("fixture.open")!;
        return { key, target: JSON.parse(localStorage.getItem("chausar.dock.open.v2." + key)!) };
      });
      expect(request.target).toMatchObject({ agent: agent.id });
      expect(request.target.chat).toBeUndefined();
      return request.key;
    };
    const first = await open(ira);
    expect(await open(nila)).not.toBe(first);
    expect(await open(ira)).toBe(first);
    await expect(page).toHaveURL(/\/chat\/new$/);
    await expect(draft).toHaveValue("Sample draft remains here");
  });
}
