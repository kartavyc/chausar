import type { Locator, Page } from "@playwright/test";
import type { WorkflowDefinition, WorkflowView } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const definition: WorkflowDefinition = {
  nodes: [
    {
      id: "start",
      kind: "trigger",
      title: "Brief ready",
      config: { on: "manual" },
      position: { x: 0, y: 0 },
    },
    {
      id: "choice",
      kind: "condition",
      title: "Check brief",
      config: { expression: "true" },
      position: { x: 330, y: 0 },
    },
    {
      id: "review",
      kind: "human",
      title: "Review brief",
      position: { x: 660, y: -160 },
      config: {
        question: "Continue?",
        choices: [
          { id: "approve", label: "Approve brief" },
          { id: "later", label: "Review later" },
        ],
      },
    },
    {
      id: "repeat",
      kind: "each",
      title: "Make samples",
      config: { items: [1, 2] },
      position: { x: 990, y: -160 },
    },
    {
      id: "model",
      kind: "model",
      title: "Write a sample",
      config: { prompt: "Write a sample" },
      position: { x: 1320, y: -300 },
    },
    {
      id: "finish",
      kind: "end",
      title: "Ready samples",
      config: { result: "Ready" },
      position: { x: 1320, y: 0 },
    },
    {
      id: "closed",
      kind: "end",
      title: "Close brief",
      config: { result: "Closed" },
      position: { x: 660, y: 200 },
    },
    {
      id: "receipt",
      kind: "transform",
      title: "Review recorded",
      config: { value: "Recorded" },
      position: { x: 990, y: 130 },
    },
  ],
  edges: [
    { from: "start", to: "choice" },
    { from: "choice", port: "yes", to: "review" },
    { from: "choice", port: "no", to: "closed" },
    { from: "review", port: "approve", to: "repeat" },
    { from: "review", to: "receipt" },
    { from: "repeat", port: "item", to: "model" },
    { from: "repeat", port: "done", to: "finish" },
  ],
};

async function fixture(app: Stage) {
  const ws = await app.workspace("Sample maker");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const { id } = (await call("workflows.save", { title: "Prepare samples", definition })) as WorkflowView;
  const get = () => call("workflows.get", { id }) as Promise<WorkflowView>;
  return { ws, id, call, get };
}

const card = (page: Page, id: string) => page.locator(`[data-workflow-step="${id}"]`);
async function drag(page: Page, from: Locator, to: Locator) {
  const [a, b] = await Promise.all([from.boundingBox(), to.boundingBox()]);
  if (!a || !b) throw new Error("Missing connection points");
  await expect
    .poll(() =>
      from.evaluate((el) => {
        const r = el.getBoundingClientRect();
        const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
        return hit === el ? "ready" : hit?.outerHTML.slice(0, 300);
      }),
    )
    .toBe("ready");
  await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 18 });
  await page.mouse.up();
}

for (const hi of [false, true]) {
  test(`repairs an approval line and reconnects a Repeat on the ${hi ? "Hindi" : "English"} desktop`, async ({
    app,
    page,
  }) => {
    await page.setViewportSize({ width: 1550, height: 930 });
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    const { ws, id, call, get } = await fixture(app);
    await app.open(page, "/workflows/" + id, ws);
    const modelOut = card(page, "model").locator(".react-flow__handle.source");
    await expect(modelOut).toBeVisible();
    await expect(card(page, "start").locator(".react-flow__handle.target")).toHaveCount(0);
    await expect(card(page, "finish").locator(".react-flow__handle.source")).toHaveCount(0);
    const revision = (await get()).revision;
    await drag(page, modelOut, card(page, "start"));
    await expect(
      page.getByText(
        hi
          ? "शुरू करें कदम से लाइन सिर्फ़ बाहर जाती है। दूसरा कदम चुनें।"
          : "Start steps only lead out. Choose another step.",
        { exact: true },
      ),
    ).toBeVisible();
    await drag(page, card(page, "repeat").locator(".react-flow__handle.target"), card(page, "finish"));
    await expect(
      page.getByText(
        hi
          ? "उस कदम से यह रास्ता नहीं निकलता। दूसरा रास्ता चुनें।"
          : "That step has no matching path out. Choose another path.",
        { exact: true },
      ),
    ).toBeVisible();
    expect((await get()).revision).toBe(revision);

    await card(page, "review").getByText("Review brief", { exact: true }).click();
    const panel = page.locator("aside").filter({ has: page.locator('input[value="Review brief"]') });
    await panel
      .getByRole("button", { name: hi ? "यह जवाब हटाएँ" : "Remove this answer", exact: true })
      .first()
      .click();
    const repair = panel.getByRole("combobox", {
      name: hi ? "Make samples तक जाने का रास्ता चुनें" : "Choose a path to Make samples",
    });
    await expect(repair).toBeVisible();
    await expect(
      panel.getByText(
        hi
          ? "Review brief से Make samples तक जाने वाला approve रास्ता मौजूद नहीं है।"
          : "The path approve from Review brief to Make samples is missing.",
        {
          exact: true,
        },
      ),
    ).toBeVisible();
    await expect
      .poll(async () => (await get()).problems)
      .toEqual(
        expect.arrayContaining([
          expect.objectContaining({ node: "review", code: "bad_edge", severity: "error" }),
        ]),
      );
    expect((await get()).definition.edges).toContainEqual({ from: "review", port: "approve", to: "repeat" });
    await expect(call("workflows.publish", { id })).rejects.toThrow(/approve.*not there any more/);
    await repair.click();
    await page.getByRole("option", { name: "Review later", exact: true }).click();
    await expect
      .poll(async () => (await get()).definition.edges)
      .toContainEqual({ from: "review", port: "later", to: "repeat" });
    expect((await get()).definition.edges).toContainEqual({ from: "review", to: "receipt" });

    await panel.getByRole("button", { name: hi ? "बंद करें" : "Close", exact: true }).click();
    await drag(page, modelOut, card(page, "repeat").locator(".react-flow__handle.target"));
    await expect
      .poll(async () => (await get()).definition.edges)
      .toContainEqual({ from: "model", to: "repeat" });
    expect((await get()).problems.filter((p) => p.severity === "error")).toEqual([]);
    await call("workflows.publish", { id });
    await page.reload();
    await expect(page.locator('.react-flow__edge[data-id="model:out>repeat"]')).toHaveCount(1);
    await expect(
      card(page, "review").getByText(hi ? "किसी भी जवाब के बाद" : "After any answer", { exact: true }),
    ).toBeVisible();
  });
}

test("reconnecting a branch on the canvas keeps the old line on an invalid drop", async ({ app, page }) => {
  await page.setViewportSize({ width: 1550, height: 930 });
  const { ws, id, get } = await fixture(app);
  await app.open(page, "/workflows/" + id, ws);
  const before = await get();
  const line = page.locator('.react-flow__edge[data-id="choice:no>closed"]');
  await expect(line).toBeVisible();
  const point = await line.locator("path[data-insert-edge]").evaluate((el: SVGPathElement) => {
    const { x, y } = el.getPointAtLength(el.getTotalLength() / 3).matrixTransform(el.getScreenCTM()!);
    return { x, y };
  });
  await page.mouse.click(point.x, point.y);
  const end = line.locator(".react-flow__edgeupdater-target");
  await expect(end).toBeVisible();
  await drag(page, end, card(page, "start"));
  await expect(
    page.getByText("Start steps only lead out. Choose another step.", { exact: true }),
  ).toBeVisible();
  expect((await get()).revision).toBe(before.revision);
  await drag(page, end, card(page, "receipt").locator(".react-flow__handle.target"));
  await expect
    .poll(async () => (await get()).definition.edges)
    .toEqual(
      definition.edges!.map((e) => (e.from === "choice" && e.port === "no" ? { ...e, to: "receipt" } : e)),
    );
});

test("the engine rejects absent ports and keeps approval fall-through valid", async ({ app }) => {
  const { call } = await fixture(app);
  const validate = (extra: NonNullable<WorkflowDefinition["edges"]>) =>
    call("workflows.validate", {
      definition: { ...definition, edges: [...definition.edges!, ...extra] },
    });
  await expect(validate([])).resolves.toMatchObject({ ok: true });
  for (const [line, node] of [
    [{ from: "model", to: "start" }, "start"],
    [{ from: "finish", to: "closed" }, "finish"],
    [{ from: "choice", to: "finish" }, "choice"],
    [{ from: "model", port: "yes", to: "repeat" }, "model"],
    [{ from: "repeat", port: "yes", to: "finish" }, "repeat"],
  ] as const) {
    await expect(validate([line])).resolves.toMatchObject({
      ok: false,
      problems: expect.arrayContaining([
        expect.objectContaining({ node, code: "bad_edge", severity: "error" }),
      ]),
    });
  }
});

test("the desktop saves matching data lines and keeps the draft when a step stops offering that data", async ({
  app,
  page,
}) => {
  await page.setViewportSize({ width: 1550, height: 930 });
  const { ws, id, get } = await fixture(app);
  await app.open(page, "/workflows/" + id, ws);
  await card(page, "receipt").getByText("Review recorded", { exact: true }).click();
  const panel = page.locator("aside").filter({ has: page.locator('input[value="Review recorded"]') });
  await panel.getByRole("button", { name: "What comes next", exact: true }).click();
  await panel.getByRole("combobox", { name: "New line type" }).click();
  await page.getByRole("option", { name: "Text", exact: true }).click();
  await panel.getByRole("combobox", { name: "Go to", exact: true }).click();
  await expect(page.getByRole("option", { name: "Make samples", exact: true })).toHaveCount(0);
  await page.getByRole("option", { name: "Close brief", exact: true }).click();
  const line = { from: "receipt", to: "closed", type: "text" };
  await expect.poll(async () => (await get()).definition.edges).toContainEqual(line);
  const prior = (await get()).revision;

  await panel.getByRole("radio", { name: "Named values", exact: true }).click();
  const refusal = page.getByRole("alert").filter({ hasText: "A data connection does not fit these steps." });
  await expect(refusal).toBeVisible();
  const reason = "Review recorded does not provide Text on Continue for Close brief.";
  await expect(refusal.getByText(reason)).toBeVisible();
  await expect(page.locator('.react-flow__edge[data-id="receipt:out>closed"]')).toHaveCount(0);
  expect((await get()).revision).toBe(prior);
  await refusal.getByRole("button", { name: "Review connection" }).click();
  await expect(panel.getByText(reason)).toBeFocused();
  await panel.getByRole("combobox", { name: "Line type to Close brief" }).click();
  await page.getByRole("option", { name: "Order only", exact: true }).click();
  await expect
    .poll(async () => (await get()).definition.edges)
    .toContainEqual({ from: line.from, to: line.to });
  expect((await get()).definition.nodes?.find((n) => n.id === "receipt")?.config).toMatchObject({
    value: {},
  });
  await expect(refusal).toHaveCount(0);
});
