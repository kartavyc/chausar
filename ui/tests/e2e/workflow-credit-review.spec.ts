import type { Approval, WorkflowView, WorkflowRunView, Receipt } from "../../src/contracts";
import { falStandIn, studio } from "./fal";
import { expect, test } from "./fixtures";

test("a tea shop checks repeated media costs and declines the first order", async ({ app, page }, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Neem Tea", { fal: true });
  const picture = { kind: "image", provider: "fal", prompt: "Neem tea in a clay cup", confirm_cost: true };
  const previous = await app.call("content.generate_quote", picture, ws);
  const steps = [
    { id: "start", kind: "trigger", config: { on: "manual" } },
    {
      id: "price",
      kind: "media",
      title: "Price check",
      config: { tool: "content.generate_quote", input: picture },
    },
    { id: "cup", kind: "media", title: "Clay cup", config: { tool: "content.generate", input: picture } },
    {
      id: "again",
      kind: "media",
      title: "Another cup",
      config: { tool: "content.generate", input: picture },
    },
    {
      id: "changed",
      kind: "media",
      title: "Updated photo",
      config: {
        tool: "content.generate",
        input: { ...picture, model: "fal-ai/flux/dev", expected_quote: previous },
      },
    },
    {
      id: "pack",
      kind: "media",
      title: "Tea packet",
      config: { tool: "content.generate", input: { ...picture, model: "fictional/pack" } },
    },
  ];
  const saved = (await app.call(
    "workflows.save",
    {
      title: "Neem tea catalogue",
      definition: {
        nodes: steps.map((n, i) => ({ ...n, position: { x: i * 300, y: 0 } })),
        edges: steps.slice(1).map((n, i) => ({ from: steps[i]!.id, to: n.id })),
      },
    },
    ws,
  )) as WorkflowView;
  const approvals = () => app.call("approvals.list", {}, ws) as Promise<Approval[]>;
  await page.setViewportSize({ width: 1450, height: 880 });
  await app.open(page, "/workflows/" + saved.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await page.locator('[data-workflow-step="cup"]').click();
  const cost = page.getByRole("group", { name: "Cost", exact: true });
  await expect(cost).toContainText("About $0.01");
  await button("Add credit estimate").click();
  const credits = page.getByRole("textbox", { name: "Provider credits for one order" });
  await credits.fill("0");
  await expect(button("Save estimate")).toBeDisabled();
  await credits.fill("5");
  await button("Save estimate").click();
  await expect(cost).toContainText("Your estimate · 5 provider credits per order");
  await button("Change credit estimate").click();
  await credits.fill("4.5");
  await button("Save estimate").click();
  const noted = "Your estimate · 4.5 provider credits per order";
  await expect(cost).toContainText(noted);
  await page.locator('[data-workflow-step="pack"]').click();
  await expect(cost).toContainText("Price not known");
  await expect(cost).not.toContainText(noted);
  await button("Add credit estimate").click();
  await credits.fill("7");
  await button("Save estimate").click();
  await expect(cost).toContainText("Your estimate · 7 provider credits per order");
  await expect(cost).toContainText("A saved permission cannot cover an unknown price.");
  await page.reload();
  await button("Check workflow").click();
  const prices = page.getByRole("region", { name: "Media costs" });
  await expect(prices).toContainText("Known estimates only · $0.02");
  const changed = prices.getByRole("group", { name: "Updated photo" });
  await expect(changed).toContainText("About $0.03");
  await expect(changed).toContainText("The saved quote differs.");
  await expect(changed).not.toContainText(noted);
  await expect(prices.getByText(noted)).toHaveCount(2);
  // Count both uses of the same note plus the unpriced model. The old quote
  // and the read-only step cannot buy anything.
  await expect(prices).toContainText("fal · 16 credits");
  await expect(prices).toContainText("These notes do not show a balance or a bill.");
  await expect(prices).toContainText("1 step has no fixed cost yet.");
  await expect(prices).toContainText("Your estimate · 7 provider credits per order");
  await expect(prices).toContainText("1 step needs owner approval");
  expect(await approvals()).toEqual([]);
  expect(((await app.call("workflows.get", { id: saved.id }, ws)) as WorkflowView).revision).toBe(
    saved.revision,
  );
  // Run the saved draft on the isolated engine. Only the local quote is allowed through.
  const run = (await app.call("workflows.run", { id: saved.id }, ws)) as { id: string };
  await expect.poll(async () => (await approvals()).length).toBe(1);
  const [pending] = await approvals();
  expect(pending).toMatchObject({
    state: "pending",
    tool: "content.generate",
    effect: "spend",
    actor: { kind: "workflow", run_id: run.id, step: "cup" },
    facts: { amount: { currency: "USD", minor: 1 } },
  });
  await page.goto(app.url + "/workflows/runs/" + run.id);
  await expect(page.getByText("Estimated $0.01 USD")).toBeVisible();
  await expect(page.getByText(noted)).toBeVisible();
  const panel = page.getByRole("complementary", { name: "Details" });
  const technical = button("Technical details");
  await expect(panel.getByText("Prompt", { exact: true })).toHaveCount(1);
  await expect(panel.getByText("$0.01", { exact: true })).toHaveCount(0);
  await expect(panel).not.toContainText(/Confirm cost|confirm_cost|PaidYes|Minor, Currency/);
  await page.screenshot({ path: info.outputPath("approval.png") });
  await technical.click();
  await expect(panel).toContainText('"confirm_cost": true');
  await button("Hide details").click();
  await button("Edit first").click();
  await page.getByRole("textbox", { name: "Prompt", exact: true }).fill("Neem tea by the window");
  await expect(page.getByText("Provider credits unknown")).toBeVisible();
  await expect(page.getByText(noted)).toHaveCount(0);
  await button("Undo my changes").click();
  await expect(page.getByText(noted)).toBeVisible();
  await page.locator('[data-workflow-step="price"]').click();
  await expect(page.getByText("Price checked. No order placed.")).toBeVisible();
  await expect(page.getByText("Estimated $0.01 USD")).toBeVisible();
  await expect(panel.getByText(noted)).toBeVisible();
  await expect(panel).toContainText(picture.prompt);
  await expect(panel).not.toContainText(/Confirm cost|confirm_cost|PaidYes|Minor, Currency|EstimateYes/);
  await expect(panel.locator("pre")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("price.png") });
  await technical.click();
  await expect(panel).toContainText('"paid": true');
  await expect(panel).toContainText('"minor": 1');
  await expect(panel).toContainText('"confirm_cost": true');
  await technical.click();
  await expect(panel.locator("pre")).toHaveCount(0);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await expect(page.getByText("आपका अनुमान · हर ऑर्डर पर प्रदाता के 4.5 क्रेडिट")).toBeVisible();
  await expect(page.getByText("अनुमानित $0.01 USD")).toBeVisible();
  await expect(page.getByText(/प्रदाता की प्रकाशित दरों/)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  expect(await approvals()).toMatchObject([{ id: pending!.id, state: "pending", input: picture }]);
  await expect(page.locator("pre")).toHaveCount(0);
  await expect(page.getByText("खर्च की पुष्टि", { exact: true })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("approval-hi.png") });
  await button("नहीं").click();
  await expect.poll(async () => (await approvals())[0]?.state).toBe("declined");
  const current = () => app.call("workflows.run_get", { id: run.id }, ws) as Promise<WorkflowRunView>;
  await expect.poll(async () => (await current()).state).toBe("failed");
  await page.reload();
  await expect(page.getByText("Neem tea catalogue", { exact: true }).first()).toBeVisible();
  await expect(button("ऑर्डर मंज़ूर करें")).toHaveCount(0);
  await page.getByText("Clay cup", { exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("आपने इसके लिए मना किया");
  await expect(page.locator("pre")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByText("Price check", { exact: true }).click();
  await expect(page.getByText("कीमत जाँची गई। कोई ऑर्डर नहीं दिया गया।")).toBeVisible();
  await expect(page.getByText("आपका अनुमान · हर ऑर्डर पर प्रदाता के 4.5 क्रेडिट")).toBeVisible();
  await expect(page.getByText("अनुमानित $0.01 USD")).toBeVisible();
  await expect(page.locator("pre")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("price-hi.png") });
  const result = await current();
  expect(result.steps.map((s) => [s.node_id, s.state])).toEqual([
    ["start", "done"],
    ["price", "done"],
    ["cup", "failed"],
  ]);
  expect(result.waits).toEqual([]);
  expect(await approvals()).toMatchObject([{ id: pending!.id, state: "declined" }]);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
  const receipts = (await app.call("receipts.list", {}, ws)) as Receipt[];
  expect(receipts.filter((r) => r.tool.startsWith("content."))).toEqual([]);
  expect(app.ai.seen).toEqual([]);
});

test("one workflow order shows the current provider charge separately from the quote", async ({
  fresh: app,
  page,
}, info) => {
  test.setTimeout(60_000);
  const provider = await falStandIn();
  try {
    const ws = await studio(app, provider.url);
    const input = { kind: "image", provider: "fal", prompt: "Tea leaves by the window", confirm_cost: true };
    const saved = (await app.call(
      "workflows.save",
      {
        title: "Tea for two",
        definition: {
          nodes: [
            { id: "start", kind: "trigger", config: { on: "manual" }, position: { x: 0, y: 0 } },
            {
              id: "leaves",
              kind: "media",
              title: "Tea leaves",
              config: { tool: "content.generate", input },
              position: { x: 300, y: 0 },
            },
          ],
          edges: [{ from: "start", to: "leaves" }],
        },
      },
      ws,
    )) as WorkflowView;
    await page.setViewportSize({ width: 1450, height: 880 });
    await app.open(page, "/workflows/" + saved.id, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await page.locator('[data-workflow-step="leaves"]').click();
    await button("Add credit estimate").click();
    await page.getByRole("textbox", { name: "Provider credits for one order" }).fill("2.75");
    await button("Save estimate").click();
    const note = "Your estimate · 2.75 provider credits per order";
    await expect(page.getByText(note)).toBeVisible();
    const run = (await app.call("workflows.run", { id: saved.id }, ws)) as { id: string };
    await expect
      .poll(async () => ((await app.call("approvals.list", {}, ws)) as Approval[])[0]?.state)
      .toBe("pending");
    await page.goto(app.url + "/workflows/runs/" + run.id);
    await expect(page.getByText("Estimated $0.01 USD")).toBeVisible();
    expect(provider.orders).toEqual([]);
    await button("Approve order").click();
    await expect(page.getByText("Checking result", { exact: true })).toBeVisible();
    const panel = page.getByRole("complementary", { name: "Details" });
    await expect(panel).toContainText("No charge recorded.");
    await expect(panel.getByText(note)).toBeVisible();
    await expect(panel).not.toContainText(/Charged|PaidYes|Confirm cost|confirm_cost|Minor, Currency/);
    await page.screenshot({ path: info.outputPath("pending.png") });
    provider.finish("COMPLETED");
    await expect(panel.getByText("Charged $0.02 USD")).toBeVisible({ timeout: 20_000 });
    await expect(panel.getByText("Estimated $0.01 USD")).toBeVisible();
    await expect(panel.getByText(note)).toBeVisible();
    await expect(panel).not.toContainText(/No charge recorded|Confirm cost|confirm_cost|Minor, Currency/);
    await expect(panel.locator("pre")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("charged.png") });
    await button("Run result").click();
    const summary = page.getByRole("dialog");
    await expect(summary).toContainText("Charged $0.02 USD");
    await expect(summary.locator("pre")).toHaveCount(0);
    await summary.getByRole("button", { name: "Technical details" }).click();
    await expect(summary).toContainText('"needs_confirmation": false');
    await page.keyboard.press("Escape");
    await button("Technical details").click();
    await expect(panel).toContainText('"needs_confirmation": false');
    await expect(panel).toContainText('"confirm_cost": true');
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await page.setViewportSize({ width: 390, height: 844 });
    await page.reload();
    await expect(button("मीडिया ऑर्डर")).toHaveCount(1);
    await button("मीडिया ऑर्डर").click();
    const orders = page.getByRole("dialog");
    await expect(orders).toContainText("लिया गया शुल्क $0.02 USD");
    await expect(orders).toContainText("अनुमानित $0.01 USD");
    await expect(orders).toContainText("आपका अनुमान · हर ऑर्डर पर प्रदाता के 2.75 क्रेडिट");
    await expect(orders.locator("pre")).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("charged-hi.png") });
    expect(provider.orders).toEqual([input.prompt]);
  } finally {
    await provider.stop();
  }
});
