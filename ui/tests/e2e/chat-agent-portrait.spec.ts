import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, GenerationProvider, Pairing, Quote } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { picture } from "./pictures";

/** Seed the stored result of an image generation and its chat card without a provider or send. */
async function generatedChat(app: Stage) {
  const ws = await app.workspace("Portrait workshop");
  const agent = (await app.call("agents.create", { name: "Fern" }, ws)) as Agent;
  const chat = (await app.call("conversations.create", { title: "Portrait samples" }, ws)) as Conversation;
  const asset = await picture(app.call, ws, "Sample portrait.png", 42);
  const generation = "gen_" + randomUUID().replaceAll("-", "");
  const message = "msg_" + randomUUID().replaceAll("-", "");
  const input = { provider: "fixture", model: "fixture", prompt: "A sample portrait", kind: "image" };
  const quote: Quote = {
    provider: input.provider,
    model: input.model,
    amount: { currency: "USD", minor: 10 },
    basis: "Fixture",
    estimate: true,
    paid: true,
  };
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    db.prepare(
      "INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'done',?,'owner',1,1)",
    ).run(
      generation,
      ws,
      input.kind,
      input.provider,
      input.model,
      input.prompt,
      JSON.stringify(input),
      JSON.stringify(quote),
      JSON.stringify([asset]),
    );
    db.prepare("UPDATE content_assets SET provenance=? WHERE id=? AND workspace_id=?").run(
      JSON.stringify({ origin: "generated", generation_id: generation, synthetic: true }),
      asset,
      ws,
    );
    const now = Date.now();
    db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'chausar','complete','A sample portrait',?,?)",
    ).run(message, ws, chat.id, now, now);
    db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)").run(
      message,
      JSON.stringify({ type: "card", kind: "asset", id: asset }),
    );
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  const read = async (id = agent.id) => (await app.call("agents.get", { id }, ws)) as Agent;
  return { ws, agent, asset, path: "/chat/" + chat.id, read };
}

const portraitAction = (page: Page) =>
  page.getByRole("button", { name: "Use as agent portrait", exact: true });
const crop = (page: Page) => page.getByRole("dialog", { name: "Crop picture", exact: true });

async function chooseFern(page: Page) {
  await portraitAction(page).press("Enter");
  const choose = page.getByRole("dialog", { name: "Use as agent portrait", exact: true });
  const review = choose.getByRole("button", { name: "Review crop" });
  await expect(review).toBeDisabled();
  await choose.getByRole("combobox", { name: "Choose an agent" }).press("Enter");
  await expect(page.getByRole("option", { name: "Other workspace agent (agent)" })).toHaveCount(0);
  await page.getByRole("option", { name: "Fern (agent)", exact: true }).press("Enter");
  await review.press("Enter");
  await expect(crop(page)).toContainText("Fern");
  return crop(page);
}

test("an owner chooses who gets a generated picture and saves the reviewed crop only", async ({
  app,
  page,
}) => {
  const { ws, agent, asset, path, read } = await generatedChat(app);
  const other = await app.workspace("Another workshop");
  await app.call("agents.create", { name: "Other workspace agent" }, other);
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, path, ws);

  const review = await chooseFern(page);
  await expect(review).toContainText("Everyone here can see it.");
  await review.getByRole("slider", { name: "Zoom" }).press("ArrowRight");
  await expect(review.getByRole("slider", { name: "Zoom" })).toHaveValue("101");
  await review.getByRole("button", { name: "Cancel" }).press("Enter");
  await expect(portraitAction(page)).toBeFocused();
  expect((await read()).portrait).toBeFalsy();

  await chooseFern(page);
  const newer = await app.call(
    "agents.set_portrait",
    {
      id: agent.id,
      previous: "",
      rgba: "eac571ff".repeat(96 * 96),
    },
    ws,
  );
  await expect(review.getByRole("button", { name: "Save picture" })).toBeDisabled();
  await expect(review.getByRole("alert")).toContainText("This picture changed.");
  await review.getByRole("button", { name: "Cancel" }).click();
  expect((await read()).portrait).toBe(newer);

  await chooseFern(page);
  const rgba = await review
    .locator("canvas[aria-hidden]")
    .evaluate((canvas: HTMLCanvasElement) =>
      Array.from(canvas.getContext("2d")!.getImageData(0, 0, 96, 96).data, (value) =>
        value.toString(16).padStart(2, "0"),
      ).join(""),
    );
  await review.getByRole("button", { name: "Save picture" }).click();
  await expect(review).toHaveCount(0);
  const revision = (await read()).portrait;
  expect(revision).toBeTruthy();
  expect(revision).not.toBe(newer);
  expect(await app.call("agents.portrait", { id: agent.id, revision }, ws)).toBe(rgba);
  expect((await read(lead.id)).portrait).toBeFalsy();
  expect(await app.call("content.generations", {}, ws)).toHaveLength(1);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);

  await chooseFern(page);
  await app.call("content.asset_archive", { id: asset }, ws);
  await expect(review).toHaveCount(0);
  await expect(portraitAction(page)).toHaveCount(0);
  expect((await read()).portrait).toBe(revision);
});

test("portrait settings open the Content form with an editable draft and its usual price decision", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Portrait prompts");
  const { id } = (await app.call("agents.create", { name: "Fern" }, ws)) as Agent;
  const path = "/agents/" + id + "?tab=details";
  const providers = (await app.call("content.providers", {}, ws)) as GenerationProvider[];
  const quotes: unknown[] = [];
  const submissions: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const request = JSON.parse(raw.toString());
      if (request.op === "content.providers") {
        const ok = providers.map((p) => ({ ...p, connected: p.id === "gemini_images" }));
        socket.send(JSON.stringify({ id: request.id, ok }));
        return;
      }
      if (["content.generate", "messages.send"].includes(request.op)) {
        submissions.push(request.op);
        socket.send(
          JSON.stringify({ id: request.id, error: { code: "denied", message: "Blocked by test" } }),
        );
        return;
      }
      if (request.op === "content.generate_quote") quotes.push(request.input);
      server.send(raw);
    });
  });
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Generate a portrait", exact: true }).click();
  const form = page.getByRole("dialog", { name: "Make with AI" });
  const prompt = form.getByRole("textbox", { name: "What to make" });
  await expect(prompt).toHaveValue(/square illustrated portrait/);
  await prompt.fill("A paper-cut fern with a cobalt background");
  expect(quotes).toEqual([]);
  await form.getByRole("button", { name: "See the price" }).click();
  await expect(form.getByRole("status")).toContainText("Nothing is sent until you agree.");
  expect(quotes).toMatchObject([{ kind: "image", prompt: "A paper-cut fern with a cobalt background" }]);
  await form.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(submissions).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});

test("loss of owner access closes the crop and removes the portrait action", async ({ app, page }) => {
  const { ws, path, read } = await generatedChat(app);
  const { code } = (await app.call("devices.pair_start", {
    name: "Sample tablet",
    role: "owner",
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { device_id: string; token: string } };
  await page.addInitScript(
    ([host, workspace]) => {
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + path);
  const review = await chooseFern(page);
  await app.call("devices.set_role", { id: ok.device_id, role: "viewer", workspaces: [ws] });
  await expect(review).toHaveCount(0);
  await expect(portraitAction(page)).toHaveCount(0);
  expect((await read()).portrait).toBeFalsy();
});
