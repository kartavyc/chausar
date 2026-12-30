import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import type { Agent, GenerateInput, Generation, GenerationProvider, Quote } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("the profile chat keeps its draft and reviews a quoted portrait for its own agent", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Portrait bindery");
  const agent = (await app.call("agents.create", { name: "Leena" }, ws)) as Agent;
  const other = (await app.call("agents.create", { name: "Other agent" }, ws)) as Agent;
  const read = async (id = agent.id) => (await app.call("agents.get", { id }, ws)) as Agent;
  const asset = await picture(app.call, ws, "Sample portrait.png", 42);
  const id = "gen_" + randomUUID().replaceAll("-", "");
  const describe = "A paper-cut fern with a cobalt background";
  const input = { kind: "image", prompt: describe, provider: "gemini_images", aspect: "1:1", count: 1 };
  const quote = (await app.call("content.generate_quote", input, ws)) as Quote;
  const providers = (await app.call("content.providers", {}, ws)) as GenerationProvider[];
  const quotes: GenerateInput[] = [];
  const submissions: GenerateInput[] = [];
  let sends = 0;

  function fixture(write: (db: DatabaseSync) => void) {
    const db = new DatabaseSync(app.home + "/chausar.sqlite");
    try {
      db.exec("PRAGMA busy_timeout=5000; BEGIN");
      write(db);
      db.exec("COMMIT");
    } finally {
      db.close();
    }
  }

  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const request = JSON.parse(raw.toString());
      const respond = (ok: unknown) => socket.send(JSON.stringify({ id: request.id, ok }));
      if (request.op === "content.providers") {
        respond(providers.map((provider) => ({ ...provider, connected: provider.id === input.provider })));
        return;
      }
      if (request.op === "messages.send") {
        sends++;
        socket.send(
          JSON.stringify({ id: request.id, error: { code: "denied", message: "Sending blocked by test" } }),
        );
        return;
      }
      if (request.op === "content.generation_review") {
        respond({ previous: null, order_key: "direct:portrait" });
        return;
      }
      if (request.op === "content.generate") {
        // A local job record stands in for the accepted order. The spend call never reaches the engine.
        submissions.push(request.input);
        const generation: Generation = {
          id,
          kind: "image",
          provider: quote.provider,
          model: quote.model,
          prompt: describe,
          quote,
          state: "queued",
          asset_ids: [],
          created_at: Date.now(),
          updated_at: Date.now(),
        };
        fixture((db) => {
          db.prepare(
            "INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'queued','[]','owner',?,?)",
          ).run(
            id,
            ws,
            generation.kind,
            generation.provider,
            generation.model,
            generation.prompt,
            JSON.stringify(request.input),
            JSON.stringify(quote),
            generation.created_at,
            generation.updated_at,
          );
        });
        respond({ needs_confirmation: false, generation, quote });
        return;
      }
      if (request.op === "content.generate_quote") quotes.push(request.input);
      server.send(raw);
    });
  });

  await app.open(page, "/agents/" + agent.id, ws);
  await page.getByRole("button", { name: "Ask for profile changes" }).press("Enter");
  const profile = page.getByRole("dialog", { name: "Profile changes for Leena" });
  const words = "Help me make a portrait and shorten the instructions.";
  await profile.getByRole("textbox", { name: "What would you like to change?" }).fill(words);
  await profile.getByRole("button", { name: "Open chat draft" }).press("Enter");
  const composer = profile.locator("textarea[data-message]");
  const draft =
    `Propose these profile changes for the agent with ID ${agent.id}. Ask me if anything is unclear.\n\n` +
    words;
  await expect(composer).toHaveValue(draft);
  const generate = profile.getByRole("button", { name: "Generate a portrait", exact: true });
  await generate.press("Enter");
  const form = page.getByRole("dialog", { name: "Make with AI" });
  const prompt = form.getByRole("textbox", { name: "What to make" });
  const seePrice = form.getByRole("button", { name: "See the price" });
  const confirm = form.getByRole("button", { name: /Make it for about/ });
  await expect(prompt).toHaveValue(/square illustrated portrait/);
  await prompt.fill("An earlier portrait idea");
  await seePrice.click();
  await expect(form.getByRole("status")).toContainText("Nothing is sent until you agree.");
  await prompt.fill(describe);
  await expect(confirm).toHaveCount(0);
  expect(submissions).toEqual([]);
  await seePrice.click();
  await expect(confirm).toBeEnabled();
  expect(quotes).toMatchObject([{ prompt: "An earlier portrait idea" }, input]);
  await confirm.press("Enter");
  await expect(form).toBeHidden();

  expect(submissions).toMatchObject([
    { ...input, confirm_cost: true, expected_quote: quote, order_key: "direct:portrait" },
  ]);
  const usePortrait = profile.getByRole("button", { name: "Use as agent portrait", exact: true });
  await expect(profile.getByText("In line", { exact: true })).toBeVisible();
  await expect(usePortrait).toHaveCount(0);
  await expect(composer).toHaveValue(draft);
  expect((await read()).portrait).toBeFalsy();

  fixture((db) => {
    db.prepare("UPDATE content_generations SET state='done', asset_ids=? WHERE workspace_id=? AND id=?").run(
      JSON.stringify([asset]),
      ws,
      id,
    );
    db.prepare("UPDATE content_assets SET provenance=? WHERE workspace_id=? AND id=?").run(
      JSON.stringify({ origin: "generated", generation_id: id, synthetic: true }),
      ws,
      asset,
    );
  });
  // A real workspace event tells the app to refresh its Content queries.
  await app.call("content.asset_update", { id: asset, name: "Generated fern.png" }, ws);
  await expect(usePortrait).toBeEnabled();
  await profile.getByRole("button", { name: "Close", exact: true }).click();
  await page.getByRole("button", { name: "Open profile chat", exact: true }).press("Enter");
  await expect(composer).toHaveValue(draft);

  const choose = page.getByRole("dialog", { name: "Use as agent portrait", exact: true });
  const crop = page.getByRole("dialog", { name: "Crop picture", exact: true });
  const save = crop.getByRole("button", { name: "Save picture" });
  async function review() {
    await usePortrait.press("Enter");
    await expect(choose).toContainText("Review the crop for Leena");
    await expect(choose.getByRole("combobox")).toHaveCount(0);
    await choose.getByRole("button", { name: "Review crop" }).press("Enter");
    await expect(crop).toContainText("Leena");
  }

  await review();
  const concurrent = await app.call(
    "agents.set_portrait",
    { id: agent.id, previous: "", rgba: "eac571ff".repeat(96 * 96) },
    ws,
  );
  await expect(save).toBeDisabled();
  await crop.getByRole("button", { name: "Cancel" }).press("Enter");
  await expect(usePortrait).toBeFocused();
  expect((await read()).portrait).toBe(concurrent);

  await review();
  await crop.getByRole("slider", { name: "Zoom", exact: true }).press("ArrowRight");
  const pixels = await crop
    .locator("canvas[aria-hidden]")
    .evaluate((canvas: HTMLCanvasElement) =>
      Array.from(canvas.getContext("2d")!.getImageData(0, 0, 96, 96).data, (byte) =>
        byte.toString(16).padStart(2, "0"),
      ).join(""),
    );
  await save.press("Enter");
  await expect(crop).toHaveCount(0);
  const revision = (await read()).portrait;
  expect(revision).toBeTruthy();
  expect(revision).not.toBe(concurrent);
  expect(await app.call("agents.portrait", { id: agent.id, revision }, ws)).toBe(pixels);
  expect((await read(other.id)).portrait).toBeFalsy();
  expect(sends).toBe(0);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toHaveLength(1);
  await expect(composer).toHaveValue(draft);
});
