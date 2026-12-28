import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { ContentProject, Quote, Render, GenerationProvider } from "../../src/contracts";
import { type Stage, expect, test } from "./fixtures";
import { picture } from "./pictures";

/** A completed, local test response with an attached media card, as produced by show. */
async function showAsset(app: Stage, page: Page, ws: string, id: string) {
  await app.open(page, "/", ws);
  const request = page.getByRole("textbox", { name: /Ask .+ to do something/ });
  await request.fill("Show the poster");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await request.press("Enter");
  await page.waitForURL(/\/chat\//);
  const conversation = new URL(page.url()).pathname.split("/").pop() ?? "";
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const reply = () =>
      db
        .prepare(
          "SELECT id FROM messages WHERE conversation_id=? AND sender='agent' AND state='complete' ORDER BY seq DESC LIMIT 1",
        )
        .get(conversation)?.id;
    await expect.poll(reply).toBeTruthy();
    db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx),-1)+1,NULL,? FROM message_parts WHERE message_id=?",
    ).run(String(reply()), JSON.stringify({ type: "card", kind: "asset", id }), String(reply()));
  } finally {
    db.close();
  }
  await page.reload();
}

test("chat reopens a library-only picture with the exact model and sources and never spends on a preview", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Copy a poster", { gemini: true });
  const other = await app.workspace("Other studio");
  const ref = await picture(app.call, ws, "frame.png", 19);
  const output = await picture(app.call, ws, "Poster.png", 28);
  const input = {
    kind: "image",
    provider: "gemini_images",
    model: "gemini-3.1-flash-image",
    prompt: "Show a wild garden",
    aspect: "9:16",
    refs: [ref],
    count: 1,
    confirm_cost: true,
  };
  const quote = (await app.call("content.generate_quote", input, ws)) as Quote;
  const id = "gen_" + output;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'done',?,'owner',1,1)",
    ).run(
      id,
      ws,
      input.kind,
      input.provider,
      input.model,
      input.prompt,
      JSON.stringify(input),
      JSON.stringify(quote),
      JSON.stringify([output]),
    );
    db.prepare("UPDATE content_assets SET file_id=NULL,provenance=? WHERE id=?").run(
      JSON.stringify({
        origin: "generated",
        generation_id: id,
        derived_from: [ref],
        provider: input.provider,
        model: input.model,
        prompt: input.prompt,
      }),
      output,
    );
  } finally {
    db.close();
  }
  await expect(app.call("content.generation_draft", { id }, other)).rejects.toThrow();
  const providers = (await app.call("content.providers", {}, ws)) as GenerationProvider[];
  let connected = true;
  const estimates: unknown[] = [];
  const submissions: unknown[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "content.providers") {
        // Local catalogue with simulated connection flags only. Submission is blocked below.
        const ok = providers.map((p) => ({
          ...p,
          connected: p.id === "openai_images" || (p.id === "gemini_images" && connected),
        }));
        socket.send(JSON.stringify({ id: req.id, ok }));
        return;
      }
      if (req.op === "content.generate") {
        submissions.push(req.input);
        socket.send(JSON.stringify({ id: req.id, error: { code: "denied", message: "Blocked by test" } }));
        return;
      }
      if (req.op === "content.generate_quote") estimates.push(req.input);
      server.send(raw);
    });
  });
  await showAsset(app, page, ws, output);
  const card = page.getByRole("region", { name: "Poster.png" });
  await expect(card.getByRole("img")).toHaveAttribute("src", /^blob:/);
  const download = page.waitForEvent("download");
  await card.getByRole("button", { name: "Download" }).click();
  expect((await download).suggestedFilename()).toBe("Poster.png");
  await card.getByRole("button", { name: "Make again" }).click();
  const dialog = page.getByRole("dialog", { name: "Make with AI" });
  await expect(dialog.getByRole("textbox", { name: "What to make" })).toHaveValue(input.prompt);
  await expect(dialog.getByRole("textbox", { name: "Model name" })).toHaveValue(input.model);
  await expect(dialog.getByRole("combobox", { name: "Shape" })).toContainText("9:16");
  await expect(dialog.getByRole("list", { name: "Selected pictures" })).toContainText("frame.png");
  await expect(dialog.getByRole("checkbox", { name: "frame.png" })).toBeChecked();
  await page.screenshot({ path: info.outputPath("reuse.png") });
  await dialog.getByRole("button", { name: "See the price" }).click();
  await expect(dialog.getByRole("status")).toContainText("published price list");
  expect(estimates.at(-1)).toMatchObject({
    provider: input.provider,
    model: input.model,
    refs: input.refs,
    aspect: input.aspect,
  });
  await dialog.getByRole("textbox", { name: "What to make" }).fill("A different view");
  await expect(dialog.getByRole("button", { name: "See the price" })).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  // Older requests can leave the aspect up to the provider. Opening one must not invent a ratio.
  const prior = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    prior.exec("PRAGMA busy_timeout = 4000");
    prior.prepare("UPDATE content_generations SET input=json_remove(input, '$.aspect') WHERE id=?").run(id);
  } finally {
    prior.close();
  }
  await app.open(page, "/content?view=generations", ws);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Reuse settings" }).click();
  await expect(dialog.getByRole("textbox", { name: "What to make" })).toHaveValue(input.prompt);
  await dialog.getByRole("button", { name: "See the price" }).click();
  await expect(dialog.getByRole("combobox", { name: "Shape" })).toContainText("Provider default");
  await expect(dialog.getByRole("status")).toBeInViewport({ ratio: 0.8 });
  await page.screenshot({ path: info.outputPath("reuse-phone.png") });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  connected = false;
  await page.reload();
  await page.getByRole("button", { name: "Reuse settings" }).click();
  await expect(dialog.getByText(/is no longer connected/)).toBeVisible();
  await expect(dialog.getByRole("button", { name: "See the price" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "OpenAI images", exact: true }).click();
  await expect(dialog.getByRole("textbox", { name: "What to make" })).toHaveValue(input.prompt);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(submissions).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toHaveLength(1);
});

test("approval from a chat is for the file seen, and an old file cannot approve an edited project", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Poster review");
  const project = (await app.call(
    "content.design_from_template",
    {
      template: "announcement",
      title: "Studio evening",
      slots: { headline: "Open studio" },
      preset: "instagram_square",
    },
    ws,
  )) as ContentProject;
  const job = (await app.call("content.render", { project_id: project.id, format: "png" }, ws)) as Render;
  const read = async () => (await app.call("content.render_get", { id: job.id }, ws)) as Render;
  await expect.poll(async () => (await read()).state, { timeout: 25000 }).toBe("done");
  const asset = (await read()).asset_id!;
  await showAsset(app, page, ws, asset);
  const card = page.getByRole("region", { name: /Studio evening/ });
  const projectState = async () =>
    ((await app.call("content.project_get", { id: project.id }, ws)) as ContentProject).state;
  await card.getByRole("button", { name: "Approve", exact: true }).click();
  await expect.poll(projectState).toBe("approved");
  const newer = (await app.call(
    "content.project_save",
    {
      id: project.id,
      version: project.version,
      body: { ...(project.body as object), slots: { headline: "New date" } },
    },
    ws,
  )) as ContentProject;
  await expect(
    app.call(
      "content.review",
      {
        id: project.id,
        action: "approve",
        expected_version: newer.version,
        expected_state: newer.state,
        expected_asset_id: asset,
      },
      ws,
    ),
  ).rejects.toThrow(/project changed/);
  await expect(card.getByText(/does not match the current project/)).toBeVisible();
  await expect(card.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await card.getByRole("button", { name: "Open project" }).click();
  await expect(page).toHaveURL(new RegExp(project.id));
  expect(await projectState()).toBe("draft");
});
