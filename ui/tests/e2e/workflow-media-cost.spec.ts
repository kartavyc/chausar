/**
 * What a media step would cost, read in the workflow editor before anything runs. The real engine
 * prices from its own list. The media connections hold no key and point at the stand-in, and each
 * test ends by checking that nothing was ordered, approved, run or published.
 */
import type { Page } from "@playwright/test";
import type { Approval, Generation, Receipt, WorkflowView } from "../../src/contracts";
import { KEYS, expect, test, type Stage } from "./fixtures";

/** Every operation the window asks the engine for. */
function operations(page: Page) {
  const asked: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const { op } = JSON.parse(String(payload)) as { op?: string };
      if (op) asked.push(op);
    }),
  );
  return asked;
}

const get = (app: Stage, ws: string, id: string) =>
  app.call("workflows.get", { id }, ws) as Promise<WorkflowView>;

/** Looking at a price orders nothing: no request, no receipt, no run, no provider traffic. */
async function nothingOrdered(app: Stage, ws: string, id: string, asked: string[]) {
  expect(asked).toEqual(expect.arrayContaining(["content.providers", "content.generate_quote"]));
  const acts = [
    "content.generate",
    "content.transcribe",
    "approvals.answer",
    "workflows.run",
    "workflows.publish",
    "workflows.test_run",
  ];
  expect(asked.filter((op) => acts.includes(op))).toEqual([]);
  expect((await app.call("content.generations", {}, ws)) as Generation[]).toEqual([]);
  const receipts = (await app.call("receipts.list", {}, ws)) as Receipt[];
  expect(receipts.filter((r) => r.tool.startsWith("content."))).toEqual([]);
  expect((await app.call("approvals.list", {}, ws)) as Approval[]).toEqual([]);
  expect(await app.call("workflows.runs", { workflow_id: id }, ws)).toMatchObject({ runs: [] });
  const now = (await get(app, ws, id)) as WorkflowView & { live_version?: number | null };
  expect(now.live_version ?? null).toBeNull();
  expect(now.state).toBe("draft");
  expect(app.ai.asked).toEqual([]);
}

test("a media step is written, priced, saved and priced again after reopening", async ({
  fresh: app,
  page,
}, info) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Media costs studio", { fal: true, gemini: true });
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  app.ai.asked = [];
  const saved = (await app.call(
    "workflows.save",
    {
      title: "Price a tea packet picture",
      definition: {
        nodes: [
          {
            id: "start",
            kind: "trigger",
            title: "Start request",
            config: { on: "manual" },
            position: { x: 0, y: 0 },
          },
        ],
        edges: [],
      },
    },
    ws,
  )) as WorkflowView;
  const asked = operations(page);
  await page.setViewportSize({ width: 1500, height: 900 });
  await app.open(page, `/workflows/${saved.id}`, ws);

  await page.getByRole("button", { name: "Add a step", exact: true }).click();
  const steps = page.getByRole("complementary", { name: "Steps to add" });
  await steps.getByPlaceholder("What should happen?").fill("Generate media");
  await steps.getByRole("option", { name: /^Generate media/ }).click();

  const details = page.getByRole("complementary", { name: "Details" });
  await expect(details.getByRole("textbox", { name: "Name of the step" })).toHaveValue("Generate media");
  const cost = details.getByRole("group", { name: "Cost", exact: true });
  const field = (name: string) => details.locator(`[data-workflow-input="input.${name}"]`);
  const write = (name: string, value: string) => field(name).getByRole("textbox").fill(value);
  const choose = async (name: string, value: string) => {
    await field(name).getByRole("combobox").click();
    await page.getByRole("option", { name: value, exact: true }).click();
  };
  const service = field("provider").getByRole("combobox", { name: "Media service" });
  const chooseService = async (name: string) => {
    await service.press("Enter");
    const option = page.getByRole("option", { name: new RegExp("^" + name) });
    await expect(option).toContainText("Not connected");
    await option.press("Enter");
    await expect(service).toHaveText(name);
  };
  const unpriced = async () => {
    await expect(cost).toContainText("Price not known");
    await expect(cost).not.toContainText("$");
  };

  await unpriced();
  await expect(cost).toContainText("Choose what to make to see the price.");
  await expect(details).not.toContainText(/content\.providers|provider id|Set to null|JSON or formula/i);
  await expect(field("confirm_cost").getByRole("combobox")).toHaveText("Check the price only");
  await choose("kind", "Picture");
  await expect(service).toHaveText("First connected service");
  // The fixture's connection rows hold no key, so no provider counts as connected.
  await expect(cost).toContainText("Nothing that can make this is connected yet.");
  await unpriced();

  await details.getByRole("button", { name: /^Show \d+ more settings$/ }).click();
  await write("prompt", "A tea packet on a wooden table");
  await chooseService("fal");
  await expect(cost).toContainText("About $0.01, from the published price list");
  await expect(cost).toContainText("fal · fal-ai/flux/schnell");
  await expect(cost).toContainText("1 picture at $0.0030 each");
  await expect(cost).toContainText("This is an estimate. The provider's bill decides what you pay.");
  await expect(cost).toContainText("fal is not connected, so this step cannot run yet.");
  await expect(cost).toContainText("Confirm cost is off, so this step only checks the price");
  await choose("confirm_cost", "Yes");
  await expect(cost).toContainText("You are asked to approve before it is sent.");

  // The figure follows the choice and never stays behind from the last one.
  await chooseService("Google Gemini images");
  await expect(cost).toContainText("About $0.07, from the published price list");
  await expect(cost).toContainText("Google Gemini images · gemini-3.1-flash-image");
  await expect(cost).not.toContainText("$0.01");
  await chooseService("fal");
  await expect(cost).toContainText("About $0.01");

  // A setting the provider cannot take gets the engine's reason and no figure.
  await write("count", "3");
  await field("count").getByRole("textbox").press("Tab");
  await expect(cost.getByRole("alert")).toContainText("This provider takes one request at a time.");
  await expect(cost).not.toContainText("$");
  await field("count")
    .getByRole("button", { name: /^Clear / })
    .click();
  await expect(cost).toContainText("About $0.01");

  // A model with no published price: no figure, and why.
  await write("model", "fictional/unlisted-model");
  await unpriced();
  await expect(cost).toContainText("fictional/unlisted-model");
  await expect(cost).toContainText("Per picture, per megapixel or per video second, by model");
  await expect(cost).toContainText("There is no figure to show beforehand.");

  const media = async () => (await get(app, ws, saved.id)).definition.nodes?.find((n) => n.kind === "media");
  const written = {
    kind: "image",
    provider: "fal",
    prompt: "A tea packet on a wooden table",
    confirm_cost: true,
  };
  await expect
    .poll(async () => (await media())?.config)
    .toEqual({ tool: "content.generate", input: { ...written, model: "fictional/unlisted-model" } });
  const step = (await media())!.id;
  const reopen = async () => {
    await page.reload();
    await page.locator(`[data-workflow-step="${step}"]`).click();
  };

  await reopen();
  await expect(service).toHaveText("fal");
  await expect(field("model").getByRole("textbox")).toHaveText("fictional/unlisted-model");
  await unpriced();
  await expect(cost).toContainText("There is no figure to show beforehand.");

  await field("model")
    .getByRole("button", { name: /^Clear / })
    .click();
  await expect(cost).toContainText("About $0.01, from the published price list");
  await expect
    .poll(async () => (await media())?.config)
    .toEqual({ tool: "content.generate", input: written });
  await reopen();
  await expect(cost).toContainText("About $0.01, from the published price list");
  await expect(cost).toContainText("You are asked to approve before it is sent.");
  await expect(details).not.toContainText(/content\.providers|provider id|Set to null|JSON or formula/i);
  await page.screenshot({ path: info.outputPath("priced.png") });

  // No preview, approval change or save from an unfinished or discarded advanced edit.
  const before = (await get(app, ws, saved.id)).revision;
  const more = field("provider").getByRole("button", { name: "Advanced options for Media service" });
  await more.press("Enter");
  await page.getByRole("menuitem", { name: "Edit as JSON or formula" }).press("Enter");
  const raw = field("provider").getByRole("textbox");
  await expect(raw).toBeFocused();
  await expect(raw).toHaveValue('"fal"');
  await raw.fill('"gemini_images"');
  await expect(field("provider").getByRole("button", { name: "Apply input" })).toBeEnabled();
  await expect(cost).toContainText("About $0.01");
  await field("provider").getByRole("button", { name: "Discard JSON edits" }).press("Enter");
  await expect(service).toBeFocused();
  await expect(service).toHaveText("fal");
  expect((await get(app, ws, saved.id)).revision).toBe(before);

  // Explicitly empty, omitted and supplied later have different stored values.
  const stored = async () => (await media())?.config?.input;
  const formula = "{{ trigger.service }}";
  await more.press("Enter");
  await page.getByRole("menuitem", { name: "Edit as JSON or formula" }).press("Enter");
  await raw.fill(formula);
  await field("provider").getByRole("button", { name: "Apply input" }).press("Enter");
  await unpriced();
  await expect.poll(stored).toEqual({ ...written, provider: formula });
  await more.press("Enter");
  await page.getByRole("menuitem", { name: /^Use an empty value/ }).press("Enter");
  await expect(service).toHaveText("Empty value");
  await unpriced();
  await expect.poll(stored).toEqual({ ...written, provider: null });
  await field("provider").getByRole("button", { name: "Clear Media service" }).press("Enter");
  await expect(service).toHaveText("First connected service");
  await expect.poll(stored).toEqual({ kind: "image", prompt: written.prompt, confirm_cost: true });
  await chooseService("fal");
  await expect.poll(stored).toEqual(written);
  await expect(cost).toContainText("About $0.01");
  await expect(cost).toContainText("You are asked to approve before it is sent.");

  await page.getByRole("button", { name: "Check workflow", exact: true }).click();
  await expect(page.getByText("2 steps checked")).toBeVisible();
  await nothingOrdered(app, ws, saved.id, asked);
});

test("hi: saved media steps reopen on a phone with known, free and unknown costs", async ({
  fresh: app,
  page,
}, info) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("मीडिया स्टूडियो", { fal: true });
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  app.ai.asked = [];
  const picture = { kind: "image", provider: "fal", prompt: "चाय का पैकेट", confirm_cost: true };
  const free = "मुफ़्त। यह इसी कंप्यूटर पर बनता है।";
  const media = [
    {
      title: "तय कीमत वाली तस्वीर",
      tool: "content.generate",
      input: picture,
      says: "लगभग $0.01, प्रकाशित मूल्य सूची से",
    },
    {
      title: "गिनती बाद में",
      tool: "content.generate",
      input: { ...picture, count: "{{ nodes.words.output.count }}" },
      says: "कितने पिछला चरण भरता है, इसलिए अभी कोई कीमत नहीं है।",
    },
    {
      title: "इसी कंप्यूटर की आवाज़",
      tool: "content.generate",
      input: { kind: "voice", prompt: "नमस्ते" },
      says: free,
    },
    {
      title: "पैसे वाले कैप्शन",
      tool: "content.transcribe",
      input: { asset_id: "asset_fictional", engine: "openai" },
      says: "कीमत पता नहीं",
    },
    {
      title: "मुफ़्त कैप्शन",
      tool: "content.transcribe",
      input: { asset_id: "asset_fictional" },
      says: free,
    },
  ];
  const nodes = [
    { id: "start", kind: "trigger", title: "शुरू", config: { on: "manual" } },
    { id: "words", kind: "transform", title: "मान", config: { value: { count: 1 } } },
    ...media.map(({ title, tool, input }, i) => ({
      id: `media_${i}`,
      kind: "media",
      title,
      config: { tool, input },
    })),
  ];
  const saved = (await app.call(
    "workflows.save",
    {
      title: "मीडिया की कीमत",
      definition: {
        nodes: nodes.map((n, i) => ({ ...n, position: { x: i * 300, y: 0 } })),
        edges: nodes.slice(1).map((n, i) => ({ from: nodes[i]!.id, to: n.id })),
      },
    },
    ws,
  )) as WorkflowView;
  const asked = operations(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, `/workflows/${saved.id}`, ws);

  const panel = page.getByRole("dialog");
  const cost = panel.getByRole("group", { name: "खर्च", exact: true });
  const openStep = (title: string) => page.locator("[data-row]").filter({ hasText: title }).click();
  for (const { title, says } of media) {
    await openStep(title);
    await expect(panel).not.toContainText(/content\.providers|provider id|Set to null|JSON or formula|UUID/i);
    if (title === media[0]!.title) {
      const service = panel.getByRole("combobox", { name: "मीडिया सेवा" });
      await expect(service).toHaveText("fal");
      await expect(panel.getByRole("combobox", { name: "क्या बनाना है" })).toHaveText("तस्वीर");
      await expect(panel.getByRole("combobox", { name: "खर्च की पुष्टि" })).toHaveText("हाँ");
      await service.press("Enter");
      await expect(page.getByRole("option", { name: "पहली जुड़ी हुई सेवा" })).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(service).toBeFocused();
      expect(
        await panel
          .locator('[data-workflow-input="input"]')
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      ).toBe(true);
    }
    await expect(cost).toContainText(says);
    if (!says.includes("$")) await expect(cost).not.toContainText("$");
    await cost.scrollIntoViewIfNeeded();
    await expect(cost).toBeInViewport();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath(`${title}.png`) });
    await panel.getByRole("button", { name: "बंद करें", exact: true }).click();
    await expect(panel).toBeHidden();
  }

  await page.reload();
  await openStep(media[1]!.title);
  await expect(cost).toContainText(media[1]!.says);
  await expect(cost).not.toContainText("$");
  // Reading and reopening changes nothing that was saved.
  expect((await get(app, ws, saved.id)).revision).toBe(saved.revision);
  expect(asked).not.toContain("workflows.save");
  await nothingOrdered(app, ws, saved.id, asked);
});
