import type { Conversation, Message } from "@/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test } from "./fixtures";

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

test("the reviewed screen question and its reply stay with the selected dock agent and workspace", async ({
  page,
  app,
  second,
}) => {
  const studio = "Mango studio";
  const here = await app.workspace(studio);
  const there = await second.workspace(studio);
  const other = await second.workspace("Other studio");
  await app.call("agents.create", { name: "Meera" }, here);
  await second.call("agents.create", { name: "Meera" }, other);
  const { id } = (await second.call("agents.create", { name: "Meera" }, there)) as { id: string };
  await second.call("agents.create", { name: "Rohan" }, there);
  await second.call("providers.connect", { id: "openai", key: KEYS.good });
  const question = "What is left in the edited selection?";
  const answer = "The green area is still visible.";
  second.ai.turns = [{ when: question, steps: [() => ({ text: answer })] }];

  const server = {
    id: new URL(second.url).host,
    name: "Studio server",
    url: second.url,
    token: second.token,
  };
  await desktopComputers(page, app, here, [server]);
  await page.setViewportSize({ width: 370, height: 490 });
  await page.addInitScript(
    ({ serverId, workspace }) => {
      if (location.origin !== "http://tauri.localhost" || !location.search.includes("compact=1")) return;
      const saved = JSON.parse(localStorage.getItem("chausar.servers")!);
      localStorage.setItem("chausar.servers", JSON.stringify({ ...saved, current: serverId }));
      sessionStorage.setItem("chausar.window-workspace." + serverId, workspace);
      Object.assign(window, {
        __CHAUSAR_SCREEN_PICKER__: true,
        __TAURI__: {
          core: {
            invoke: async (command: string) => {
              if (command === "agent_dock") return;
              if (command === "device_palettes") return { palettes: [], skipped: 0, limited: false };
              if (command !== "select_screen") throw new Error(command);
              const canvas = document.createElement("canvas");
              canvas.width = 100;
              canvas.height = 60;
              const ctx = canvas.getContext("2d")!;
              ctx.fillStyle = "#00ff00";
              ctx.fillRect(0, 0, 100, 60);
              ctx.fillStyle = "#ff0000";
              ctx.fillRect(45, 25, 10, 10);
              const blob = await new Promise<Blob>((resolve) => canvas.toBlob((value) => resolve(value!)));
              return blob.arrayBuffer();
            },
          },
        },
      });
    },
    { serverId: server.id, workspace: there },
  );
  const uploads: { origin: string; workspace: string | undefined }[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (request.method() === "POST" && url.pathname === "/files") {
      uploads.push({ origin: url.origin, workspace: request.headers()["x-chausar-workspace"] });
    }
  });

  // Seed the saved computer before loading the dock.
  await page.goto("http://tauri.localhost/");
  await page.goto("http://tauri.localhost/?compact=1");
  await page.getByRole("button", { name: /^Meera/ }).click();
  const more = page.locator("[data-composer-controls]").getByRole("button", { name: "More actions" });
  const ask = page.getByRole("menuitem", { name: "Ask about screen" });
  await more.click();
  await ask.click();
  const dialog = page.getByRole("dialog", { name: "Ask about screen" });
  await expect(dialog).toContainText("Agent: Meera");
  await expect(dialog).toContainText("Server: Studio server");
  await expect(dialog).toContainText("Workspace: Mango studio");
  await dialog.getByRole("textbox").fill("Discarded question");
  await dialog.getByRole("button", { name: "Discard", exact: true }).click();
  const editor = page.locator("textarea[data-message]");
  await expect(editor).toHaveValue("");
  await expect(page.getByRole("button", { name: "Remove Screen selection.png" })).toHaveCount(0);
  expect(uploads).toEqual([]);

  await more.click();
  await ask.click();
  const canvas = dialog.locator('canvas[aria-label="Screen selection"]');
  await canvas.scrollIntoViewIfNeeded();
  const bounds = (await canvas.boundingBox())!;
  await page.mouse.move(bounds.x + bounds.width * 0.3, bounds.y + bounds.height * 0.3);
  await page.mouse.down();
  await page.mouse.move(bounds.x + bounds.width * 0.7, bounds.y + bounds.height * 0.7);
  await page.mouse.up();
  await expect(dialog.getByRole("button", { name: "Undo cover" })).toBeEnabled();
  await dialog.getByRole("textbox", { name: "Add a question" }).fill(question);
  await dialog.getByRole("button", { name: "Add to message" }).click();
  await expect(editor).toHaveValue(question);
  await expect(page.getByRole("button", { name: "Remove Screen selection.png" })).toBeVisible();
  expect(uploads).toEqual([]);
  expect(await second.call("conversations.list", {}, there)).toEqual([]);

  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByRole("article", { name: "You said" })).toContainText(question);
  await expect(page.getByRole("article", { name: "Meera said" })).toContainText(answer);
  await expect(page).toHaveURL("http://tauri.localhost/?compact=1");
  expect(uploads).toEqual([{ origin: second.url, workspace: there }]);
  const pixels = await page.getByRole("img", { name: "Screen selection.png" }).evaluate(async (element) => {
    const image = element as HTMLImageElement;
    await image.decode();
    const ctx = new OffscreenCanvas(100, 60).getContext("2d")!;
    ctx.drawImage(image, 0, 0);
    return [Array.from(ctx.getImageData(50, 30, 1, 1).data), Array.from(ctx.getImageData(5, 5, 1, 1).data)];
  });
  expect(pixels).toEqual([
    [0, 0, 0, 255],
    [0, 255, 0, 255],
  ]);
  const chats = (await second.call("conversations.list", {}, there)) as Conversation[];
  expect(chats).toHaveLength(1);
  expect(chats[0]).toMatchObject({ workspace_id: there, agent_ids: [id], kind: "direct" });
  const messages = (await second.call(
    "messages.list",
    { conversation_id: chats[0]!.id },
    there,
  )) as Message[];
  expect(messages.filter((message) => message.sender.kind === "owner")).toHaveLength(1);
  expect(messages.find((message) => message.sender.kind === "agent")?.sender).toMatchObject({ agent_id: id });
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  expect(await second.call("conversations.list", {}, other)).toEqual([]);
});
