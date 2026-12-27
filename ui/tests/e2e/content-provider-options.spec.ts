import type { GenerationProvider } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("the provider controls match the current adapter and a quote never submits", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio options");
  await picture(app.call, ws, "garden.png", 72);
  const catalogue = (await app.call("content.providers", {}, ws)) as GenerationProvider[];
  const estimates: unknown[] = [];
  let submissions = 0;
  // Use the real engine's options and quote calculator. Only the connected status is
  // simulated. No real credentials and no way for the test to submit a paid request.
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "content.providers") {
        socket.send(JSON.stringify({ id: req.id, ok: catalogue.map((p) => ({ ...p, connected: true })) }));
        return;
      }
      if (req.op === "content.generate") {
        submissions++;
        socket.send(
          JSON.stringify({ id: req.id, error: { message: "Submission blocked by test", code: "denied" } }),
        );
        return;
      }
      if (req.op === "content.generate_quote") estimates.push(req.input);
      server.send(raw);
    });
  });
  await app.open(page, "/content?view=generations", ws);
  await page.getByRole("button", { name: "Make with AI" }).click();
  const dialog = page.getByRole("dialog", { name: "Make with AI" });
  await dialog.getByRole("textbox", { name: "What to make" }).fill("Open garden");
  const provider = dialog.getByRole("combobox", { name: "Made by" });
  const shape = dialog.getByRole("combobox", { name: "Shape" });
  const ask = dialog.getByRole("button", { name: "See the price" });
  await shape.click();
  await page.getByRole("option", { name: /2:3/ }).click();
  await dialog.getByRole("combobox", { name: "How many" }).click();
  await page.getByRole("option", { name: "2", exact: true }).click();
  await ask.click();
  await expect(dialog.getByRole("status")).toBeVisible();
  expect(estimates.at(-1)).toMatchObject({ provider: "openai_images", count: 2, aspect: "2:3" });
  await provider.click();
  await page.getByRole("option", { name: /Gemini/ }).click();
  await expect(dialog.getByRole("combobox", { name: "How many" })).toHaveCount(0);
  await ask.click();
  await expect(dialog.getByRole("status")).toContainText("published price list");
  expect(estimates.at(-1)).toMatchObject({ provider: "gemini_images", count: 1 });
  await dialog.getByRole("radio", { name: "Video", exact: true }).click();
  await provider.click();
  await page.getByRole("option", { name: "fal", exact: true }).click();
  await expect(ask).toHaveAttribute("aria-disabled", "true");
  await dialog.getByRole("checkbox", { name: "garden.png" }).click();
  await dialog.getByRole("combobox", { name: "Seconds" }).click();
  await expect(page.getByRole("option")).toHaveCount(2);
  await page.getByRole("option", { name: "10", exact: true }).click();
  await ask.click();
  await expect(dialog.getByRole("status")).toContainText("10 seconds");
  expect(estimates.at(-1)).toMatchObject({ provider: "fal", seconds: 10 });
  await expect(dialog.getByRole("status")).toBeInViewport({ ratio: 0.9 });
  await page.screenshot({ path: info.outputPath("video-quote.png") });
  await dialog.getByRole("radio", { name: "Voiceover" }).click();
  await provider.click();
  await page.getByRole("option", { name: "ElevenLabs" }).click();
  await expect(ask).toHaveAttribute("aria-disabled", "true");
  await dialog.getByRole("textbox", { name: "ElevenLabs voice ID" }).fill("voice_fixture");
  await ask.click();
  await expect(dialog.getByRole("status")).toContainText("published price list");
  expect(estimates.at(-1)).toMatchObject({ provider: "elevenlabs", voice: "voice_fixture", refs: [] });
  await dialog.getByRole("radio", { name: "3D model" }).click();
  await expect(ask).toHaveAttribute("aria-disabled", "true");
  await expect(dialog.getByRole("textbox", { name: "Model name" })).toBeVisible();
  await page.keyboard.press("Escape");
  expect(submissions).toBe(0);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});

test("history identifies an estimate and opens the exact output from this workspace", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Generation history");
  const photo = await picture(app.call, ws, "entry.png", 42);
  const quote = await app.call(
    "content.generate_quote",
    { provider: "gemini_images", kind: "image", prompt: "Garden" },
    ws,
  );
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "content.generations") {
        socket.send(
          JSON.stringify({
            id: req.id,
            ok: [
              {
                id: "test_result",
                state: "done",
                provider: "gemini_images",
                model: "gemini-3.1-flash-image",
                prompt: "Garden",
                quote,
                asset_ids: [photo],
              },
            ],
          }),
        );
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/content?view=generations", ws);
  await expect(page.getByText(/Estimated /)).toBeVisible();
  await page.getByRole("button", { name: "Open results" }).click();
  const modal = page.getByRole("dialog", { name: "Generated files" });
  await expect(modal.getByRole("img", { name: "entry.png" })).toHaveAttribute("src", /^blob:/);
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    modal.getByRole("button", { name: "Download" }).click(),
  ]);
  expect(download.suggestedFilename()).toBe("entry.png");
  expect(await download.failure()).toBeNull();
});
