import { expect, test } from "./fixtures";

test("the agent dock pins an agent, sends once and reopens the same chat", async ({ page, app }, info) => {
  const ws = await app.workspace("Mango studio");
  const meera = (await app.call("agents.create", { name: "Meera", role: "Research assistant" }, ws)) as {
    id: string;
  };
  await app.call("agents.create", { name: "Rohan" }, ws);
  await page.setViewportSize({ width: 390, height: 610 });
  await app.open(page, "/index.html?compact=1", ws);
  const choose = page.getByRole("button", { name: /^Meera/ });
  await expect(choose).toBeVisible();
  await page.screenshot({ path: info.outputPath("dock.png") });
  await page.getByRole("button", { name: "Dock settings" }).click();
  await page.getByRole("checkbox", { name: "Meera" }).click();
  await page.getByRole("button", { name: "Done", exact: true }).click();
  await expect(page.getByRole("button", { name: /Rohan/ })).toHaveCount(0);
  await choose.click();
  const input = page.getByRole("textbox").first();
  await input.fill("Suggest a first project for Mango studio.");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByRole("article").nth(1)).toBeVisible();
  const chats = (await app.call("conversations.list", {}, ws)) as {
    id: string;
    agent_ids: string[];
    kind: string;
  }[];
  const mine = chats.filter((c) => c.agent_ids.includes(meera.id));
  expect(mine).toHaveLength(1);
  expect(mine[0]!.kind).toBe("direct");
  await page.screenshot({ path: info.outputPath("dock-reply.png") });
  await page.reload();
  await expect(choose).toBeVisible();
  await expect(page.getByText("Suggest a first project for Mango studio.")).toHaveCount(0);
  await choose.click();
  await expect(page.getByRole("article").nth(1)).toBeVisible();
  await page.getByRole("button", { name: "Open full chat" }).click();
  await expect(page).toHaveURL(app.url + "/chat/" + mine[0]!.id);
  await expect(page.getByRole("article").nth(1)).toBeVisible();
});

test("dock drafts stay with each agent and cannot silently become a group chat", async ({ page, app }) => {
  const ws = await app.workspace("Personal");
  await app.call("agents.create", { name: "Anu" }, ws);
  await app.call("agents.create", { name: "Dev" }, ws);
  await app.open(page, "/?compact=1", ws);
  const anu = page.getByRole("button", { name: /^Anu/ });
  await anu.click();
  const input = page.getByRole("textbox").first();
  await input.fill("Anu draft");
  await page.getByRole("button", { name: "Choose an agent" }).click();
  await page.getByRole("button", { name: /^Dev/ }).click();
  await expect(input).toHaveValue("");
  await page.getByRole("button", { name: "Choose an agent" }).click();
  await anu.click();
  await expect(input).toHaveValue("Anu draft");
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(app.url + "/");
});

test("a small desktop dock keeps keyboard shortcuts, hides chat history and does not stop work", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("North studio");
  await app.call("agents.create", { name: "Ira" }, ws);
  await page.setViewportSize({ width: 370, height: 490 });
  await app.open(page, "/", ws);
  await page.addInitScript(() => {
    const events = new Map<string, () => void>();
    const host = window.location.origin;
    const token = JSON.parse(localStorage.getItem("chausar.servers")!).servers.find(
      (s: { url: string }) => s.url === host,
    ).token;
    Object.assign(window, {
      __CHAUSAR__: { url: host, token, platform: "desktop" },
      __TAURI__: {
        core: {
          invoke: async (name: string, args: { action: string }) => {
            if (name === "agent_dock" && args.action === "hide") events.get("dock-hidden")?.();
          },
        },
        event: {
          listen: async (name: string, f: () => void) => {
            events.set(name, f);
            return () => events.delete(name);
          },
        },
      },
    });
  });
  let release: (() => void) | undefined;
  let sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let target: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { op?: string; id?: number };
      if (frame.op === "messages.send") {
        target = frame.id;
        sends++;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id?: number; ok?: unknown };
      if (target !== undefined && frame.id === target && frame.ok) {
        release = () => socket.send(message);
      } else socket.send(message);
    });
  });
  await page.goto(app.url + "/?compact=1");
  const ira = page.getByRole("button", { name: /^Ira/ });
  await ira.click();
  const box = page.getByRole("textbox").first();
  await box.fill("Prepare a project summary");
  await box.press("Enter");
  await expect.poll(() => !!release).toBeTruthy();
  await page.keyboard.press("Escape");
  await expect(ira).toBeVisible();
  release!();
  await expect(ira).toBeEnabled();
  expect(sends).toBe(1);
  await expect(page.getByRole("article")).toHaveCount(0);
  await ira.click();
  await expect(page.getByRole("article").nth(1)).toBeVisible();
});
