import { expect, test } from "./fixtures";

for (const width of [1280, 390])
  test(
    "discover apps and use only the reviewed browser sign-in route " + width,
    async ({ page, app }, info) => {
      const ws = await app.workspace("Chat apps " + width);
      const calls: string[] = [];
      const searches: string[] = [];
      const opened: string[] = [];
      await page.exposeFunction("recordTab", (url: string) => opened.push(url));
      await page.addInitScript(() => {
        window.open = (url) => {
          void (window as unknown as { recordTab: (s: string) => void }).recordTab(String(url));
          return null;
        };
      });
      // Stop every external operation at this boundary. The signed-out server
      // reports public tools, which must never count as a working login.
      await page.routeWebSocket(/.*/, (socket) => {
        const host = socket.connectToServer();
        socket.onMessage((raw) => {
          const msg = JSON.parse(String(raw));
          const reply = (ok: unknown) => socket.send(JSON.stringify({ id: msg.id, ok }));
          if (msg.op === "mcp.list")
            return reply([
              {
                id: "studio",
                title: "Studio account",
                name: "studio",
                state: "ready",
                signed_in: false,
                enabled: true,
                tools: [],
                transport: { kind: "http", url: "https://api.hindsight.ai/mcp", headers: {} },
              },
            ]);
          if (msg.op === "mcp.directory") {
            searches.push(msg.input?.query);
            return reply({
              entries: [
                { name: "Hindsight", url: "https://unreviewed.example/mcp", description: "Community" },
              ],
            });
          }
          if (msg.op?.startsWith("mcp.")) {
            calls.push(msg.op);
            return reply(
              msg.op === "mcp.sign_in"
                ? { open_url: "https://api.hindsight.ai/oauth/authorize?state=local" }
                : {},
            );
          }
          host.send(raw);
        });
        host.onMessage((raw) => socket.send(raw));
      });
      await page.setViewportSize({ width, height: 870 });
      await app.open(page, "/market", ws);
      const find = page.getByRole("searchbox", { name: "Search the marketplace" });
      const browse = page.getByRole("button", { name: "Browse apps" });
      await expect(browse).toBeInViewport();
      await browse.click();
      await expect(page.getByRole("dialog", { name: "Browse MCP servers" })).toBeVisible();
      await page.keyboard.press("Escape");
      await find.fill("memory notes");
      const section = page.getByRole("region", { name: "Apps for chat" });
      await expect(section.getByRole("button", { name: "Connect Mem0", exact: true })).toBeVisible();
      await expect(section.getByRole("button", { name: "Connect Hindsight", exact: true })).toBeVisible();
      await expect(page.getByRole("group", { name: "Kind", exact: true })).toHaveCount(0);
      await expect(page.getByText("Nothing matches that.")).toHaveCount(0);
      expect(opened).toEqual([]);
      expect(calls).toEqual([]);
      expect(searches).toEqual([]);
      await page.screenshot({ path: info.outputPath("apps.png") });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      await section.getByRole("button", { name: "Connect Hindsight", exact: true }).click();
      await expect.poll(() => opened).toEqual(["https://api.hindsight.ai/oauth/authorize?state=local"]);
      await expect(section.getByRole("button", { name: "Reopen browser" })).toBeVisible();
      expect(calls).toEqual(["mcp.sign_in"]);
      await find.fill("elsewhere");
      await page.getByRole("button", { name: "Browse apps" }).click();
      const dialog = page.getByRole("dialog", { name: "Browse MCP servers" });
      const search = dialog.getByRole("button", { name: "Search public MCP directory" });
      await expect(dialog.getByLabel("Find an app")).toHaveValue("elsewhere");
      expect(searches).toEqual([]);
      await search.click();
      await expect(dialog.getByText("https://unreviewed.example/mcp")).toBeVisible();
      await expect(dialog.getByRole("button", { name: "Connect Hindsight" })).toHaveCount(0);
      expect(searches).toEqual(["elsewhere"]);
      await dialog.getByLabel("Find an app").fill("me@example.org");
      await expect(search).toBeDisabled();
      await dialog.getByLabel("Find an app").fill("sk-not-a-secret");
      await expect(search).toBeDisabled();
      expect(calls).toEqual(["mcp.sign_in"]);
      expect(opened).toHaveLength(1);
      await page.keyboard.press("Escape");
      await expect(find).toHaveValue("elsewhere");
    },
  );
