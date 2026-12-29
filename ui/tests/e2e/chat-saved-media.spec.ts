import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Asset, AssetList, Conversation, File, Part } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { picture, png } from "./pictures";

async function recording(page: Page) {
  const data = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d")!;
    const stream = canvas.captureStream(15);
    const recorder = new MediaRecorder(stream, { mimeType: "video/webm;codecs=vp8" });
    const chunks: Blob[] = [];
    recorder.ondataavailable = (e) => chunks.push(e.data);
    const done = new Promise<void>((resolve) => (recorder.onstop = () => resolve()));
    recorder.start();
    for (let i = 0; i < 8; i++) {
      ctx.fillRect(i * 20, 0, 20, 100);
      await new Promise((resolve) => setTimeout(resolve, 80));
    }
    recorder.stop();
    await done;
    stream.getTracks().forEach((track) => track.stop());
    return Array.from(new Uint8Array(await new Blob(chunks).arrayBuffer()));
  });
  return Buffer.from(data).toString("base64");
}

// A stored reply only. No send, provider call, order or approval.
async function seed(app: Stage, ws: string, parts: Part[], video?: string) {
  const agent = (await app.call("agents.lead", {}, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Summer catalogue", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const id = "msg_" + chat.id;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const now = Date.now();
    if (video) {
      const input = {
        kind: "video",
        prompt: "Summer clip",
        provider: "fixture",
        model: "fixture",
        confirm_cost: true,
      };
      const quote = { provider: "fixture", model: "fixture", paid: true, estimate: true, basis: "Fixture" };
      db.prepare(
        "INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at) VALUES('gen_summer',?,'video','fixture','fixture','Summer clip',?,?,'done',?,'owner',?,?)",
      ).run(ws, JSON.stringify(input), JSON.stringify(quote), JSON.stringify([video]), now, now);
      db.prepare("UPDATE content_assets SET provenance=? WHERE id=? AND workspace_id=?").run(
        JSON.stringify({ origin: "generated", generation_id: "gen_summer", synthetic: true }),
        video,
        ws,
      );
    }
    db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at) VALUES(?,?,?,'agent',?,'complete','Summer catalogue',?,?)",
    ).run(id, ws, chat.id, agent.id, now, now);
    const insert = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,?,?)");
    parts.forEach((part, i) => insert.run(id, i, JSON.stringify(part)));
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return "/chat/" + chat.id;
}

test("a completed order plays the saved clip in chat after a link fails, without repeating the order", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Summer studio");
  const { asset } = (await app.call(
    "content.asset_import",
    { name: "Summer.webm", base64: await recording(page) },
    ws,
  )) as { asset: Asset };
  const reported = {
    id: "gen_summer",
    kind: "video",
    asset_ids: ["ast_untrusted"],
    url: "https://media.invalid/clip",
  };
  const path = await seed(
    app,
    ws,
    [
      {
        type: "tool",
        call: "place",
        title: "Make a video",
        name: "content.generate",
        state: "done",
        output: { needs_confirmation: false, generation: reported },
      },
      {
        type: "tool",
        call: "check",
        title: "Check the video",
        name: "content.generation_get",
        state: "done",
        input: { id: "gen_summer" },
        output: reported,
      },
      { type: "text", text: "![Old preview](https://media.invalid/poster)" },
    ],
    asset.id,
  );
  const orders: string[] = [];
  const quotes: unknown[] = [];
  // The engine checks the saved draft. Only the fixture catalogue and price
  // are simulated. Refuse any attempt to submit an order.
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const { op, id, input } = JSON.parse(raw.toString());
      if (op === "content.providers") {
        const provider = {
          id: "fixture",
          title: "Fixture",
          paid: true,
          connected: true,
          kinds: ["video"],
          options: [{ kind: "video", seconds: [5], aspects: ["16:9"] }],
        };
        return socket.send(JSON.stringify({ id, ok: [provider] }));
      }
      if (op === "content.generate_quote") {
        quotes.push(input);
        const quote = {
          provider: "fixture",
          model: "fixture",
          paid: true,
          estimate: true,
          basis: "Local fixture",
          amount: { currency: "USD", minor: 45 },
        };
        return socket.send(JSON.stringify({ id, ok: quote }));
      }
      if (op === "content.generate") {
        orders.push(op);
        return socket.send(
          JSON.stringify({ id, error: { code: "denied", message: "Test blocked submission" } }),
        );
      }
      server.send(raw);
    });
  });
  const links: string[] = [];
  const outside: string[] = [];
  await page.route("**/*", async (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== app.url) {
      outside.push(url.origin);
      return route.abort();
    }
    if (url.pathname === "/files/" + asset.id) {
      const link = url.searchParams.get("link");
      if (link && url.searchParams.get("ws") === ws && url.searchParams.get("sig")) links.push(link);
      if (links.length === 1) return route.fulfill({ status: 403 });
    }
    return route.continue();
  });
  await app.open(page, path, ws);
  const card = page.getByRole("region", { name: asset.name });
  await expect(card.getByRole("button", { name: "Try again" })).toBeVisible();
  await card.getByRole("button", { name: "Try again" }).press("Enter");
  const player = card.locator("video");
  await expect(player).toHaveAttribute("src", /^blob:/);
  await expect(player).toHaveJSProperty("videoWidth", 300);
  await expect(player).toHaveJSProperty("paused", true);
  await player.evaluate((el: HTMLVideoElement) => el.play());
  await expect.poll(() => player.evaluate((el: HTMLVideoElement) => el.currentTime)).toBeGreaterThan(0);
  expect(new Set(links).size).toBe(2);
  expect(outside).toEqual([]);
  await app.call("content.asset_archive", { id: asset.id }, ws);
  await expect(card.getByText("Archived")).toBeVisible();
  await expect(player).toHaveCount(0);
  await card.getByRole("button", { name: "Restore" }).click();
  await expect(player).toHaveJSProperty("videoWidth", 300);
  await card.getByRole("button", { name: "Make again" }).click();
  const form = page.getByRole("dialog", { name: "Make with AI" });
  const prompt = form.getByRole("textbox", { name: "What to make" });
  await expect(prompt).toHaveValue("Summer clip");
  expect(quotes).toEqual([]);
  await form.getByRole("button", { name: "See the price" }).click();
  await expect(form.getByRole("status")).toContainText("Nothing is sent until you agree.");
  await expect(form.getByRole("button", { name: /Make it for about .*0.45/ })).toBeVisible();
  expect(quotes).toMatchObject([{ kind: "video", prompt: "Summer clip", provider: "fixture" }]);
  await prompt.fill("A longer afternoon");
  await expect(form.getByRole("button", { name: "See the price" })).toBeVisible();
  await form.getByRole("button", { name: "Cancel" }).click();
  expect(orders).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toHaveLength(1);
});

test("an old signed link reopens its saved picture on request, even after restart, in narrow Hindi chat", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Monsoon studio");
  const id = await picture(app.call, ws, "Monsoon.png");
  const { url } = (await app.call("content.asset_link", { id }, ws)) as { url: string };
  const path = await seed(app, ws, [
    { type: "text", text: "[Poster](" + url + ") · [Other](" + url.replace(ws, "ws_other") + ")" },
  ]);
  await app.kill();
  await app.restart();
  const fetches: string[] = [];
  await page.route("**/files/ast_*", async (route) => {
    fetches.push(route.request().url());
    return route.continue();
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, path, ws);
  const log = page.getByRole("log");
  await expect(log.getByText(/यह लिंक दूसरे कार्यक्षेत्र/)).toBeVisible();
  expect(fetches).toEqual([]);
  await log.getByRole("button", { name: "सहेजा गया नतीजा खोलें" }).press("Enter");
  const dialog = page.getByRole("dialog", { name: "सहेजा गया नतीजा खोलें" });
  const image = dialog.getByRole("img", { name: "Monsoon.png" });
  await expect(image).toHaveJSProperty("naturalWidth", 320);
  expect(fetches).toHaveLength(1);
  expect(fetches.includes(app.url + url)).toBe(false);
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await app.call("content.generations", {}, ws)).toHaveLength(0);
});

test("saving a reply keeps its exact revision and rejects a message changed before import", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Catalogue drafts");
  const file = (await app.call("files.write", { path: "Draft.png", base64: png(170, 80) }, ws)) as File;
  const attachment = {
    type: "file",
    file_id: file.id,
    version: file.version,
    name: file.name,
    sha256: file.sha256,
    size: file.size,
    mime: file.mime,
  } as const;
  const path = await seed(app, ws, [attachment]);
  await app.call("files.write", { path: file.path, base64: png(90, 60), expect_version: 1 }, ws);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.display-privacy", JSON.stringify({ pictures: false })),
  );
  await app.open(page, path, ws);
  const log = page.getByRole("log");
  const save = log.getByRole("button", { name: "Save Draft.png in Content" });
  await expect(save).toBeVisible();
  await expect(log.getByRole("img", { name: "Draft.png" })).toHaveCount(0);
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=4000");
    db.prepare("UPDATE messages SET updated_at=updated_at+1 WHERE conversation_id=?").run(
      path.split("/").at(-1)!,
    );
  } finally {
    db.close();
  }
  await save.click();
  await expect(log.getByRole("alert")).toContainText("Check the original message");
  const library = async () => (await app.call("content.assets", {}, ws)) as AssetList;
  expect((await library()).total).toBe(0);
  await page.reload();
  await save.press("Enter");
  await log.getByRole("button", { name: "Open saved result" }).click();
  const dialog = page.getByRole("dialog", { name: "Open saved result" });
  await expect(dialog.getByRole("button", { name: "Preview" })).toBeVisible();
  await expect(dialog.locator("img")).toHaveCount(0);
  await dialog.getByRole("button", { name: "Preview" }).click();
  await expect(dialog.getByRole("img", { name: file.name })).toHaveJSProperty("naturalWidth", 170);
  expect((await library()).assets.map((a) => a.sha256)).toEqual([file.sha256]);
  expect(await app.call("content.generations", {}, ws)).toHaveLength(0);
});
