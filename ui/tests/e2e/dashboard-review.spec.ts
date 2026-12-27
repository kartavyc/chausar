import type { Dashboard } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Partner review");
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Hidden board name",
      pages: [
        {
          title: "Hidden page name",
          widgets: [
            { kind: "stat", title: "Leads", query: { type: "lead", search: "private filter" } },
            { kind: "text", title: "Director memo", options: { text: "private memo" } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  const widget = d.pages[0]!.widgets![0]!.id;
  await app.call("dashboards.comment", { id: d.id, widget, text: "Clarify which leads." }, ws);
  await app.call("dashboards.comment", { id: d.id, widget, text: "off the record" }, ws);
  app.ai.asked = [];
  const answer = (changes: unknown[]) =>
    app.ai.turns.push({
      when: "Suggest dashboard edits for review",
      steps: [() => ({ text: JSON.stringify({ changes }) })],
    });
  const read = async () => (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  return { d, ws, answer, read };
}
const title = { card: 1, field: "title", value: "New sales leads" };
test("review only chosen dashboard details and apply one suggestion without touching another", async ({
  app,
  page,
}, info) => {
  const { d, ws, answer, read } = await setup(app);
  answer([title, { card: 1, field: "width", value: "12" }]);
  let payload = "";
  page.on("websocket", (s) =>
    s.on("framesent", (e) => {
      if (String(e.payload).includes('"op":"agents.ask"')) payload = String(e.payload);
    }),
  );
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Comments" }).click();
  const dialog = page.getByRole("dialog");
  const click = (name: string) => dialog.getByRole("button", { name, exact: true }).click();
  const check = (name: string) => dialog.getByRole("checkbox", { name, exact: true }).click();
  await click("Suggest edits");
  await check("Leads");
  await check("Clarify which leads.");
  await page.screenshot({ path: info.outputPath("choose.png") });
  await click("Review request");
  await expect(dialog).toContainText("Clarify which leads.");
  await expect(dialog).not.toContainText("off the record");
  expect(payload).toBe("");
  await click("Ask AI");
  await expect(dialog).toContainText("New sales leads", { timeout: 12000 });
  expect(payload).toContain('"tools":[]');
  const body = JSON.stringify(app.ai.asked);
  expect(body).toContain("Clarify which leads.");
  for (const secret of [
    d.id,
    d.pages[0]!.widgets![0]!.id!,
    "Hidden board name",
    "Hidden page name",
    "private filter",
    "Director memo",
    "private memo",
    "off the record",
  ])
    expect(body).not.toContain(secret);
  await check("Width in columns · Leads");
  await expect(dialog).toContainText("Also moves these cards");
  await check("Width in columns · Leads");
  await check("Title · Leads");
  await page.screenshot({ path: info.outputPath("review.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("mobile.png") });
  expect((await read()).version).toEqual(d.version);
  await click("Apply selected (1)");
  await expect(dialog).toHaveCount(0);
  const after = await read();
  expect(after.version).toBe(d.version + 1);
  expect(after.pages[0]!.widgets).toEqual([
    { ...d.pages[0]!.widgets![0], title: title.value },
    d.pages[0]!.widgets![1],
  ]);
});

test("a refused suggestion preserves the draft and a competing edit blocks the stale result", async ({
  app,
  page,
}) => {
  const { d, ws, answer, read } = await setup(app);
  answer([{ ...title, card: 8 }]);
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Suggest edits" }).click();
  const dialog = page.getByRole("dialog");
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await dialog.getByRole("checkbox", { name: "Leads", exact: true }).click();
  const input = dialog.getByLabel("What should change?");
  await input.fill("Make the title clearer");
  await button("Review request").click();
  await button("Ask AI").click();
  await expect(dialog).toContainText("Your draft is still here.", { timeout: 12000 });
  await button("Edit request").click();
  await expect(input).toHaveValue("Make the title clearer");
  answer([title]);
  await button("Review request").click();
  await button("Ask AI").click();
  await dialog.getByRole("checkbox", { name: "Title · Leads" }).click({ timeout: 12000 });
  await app.call(
    "dashboards.save",
    { id: d.id, version: d.version, title: "A teammate changed this", pages: d.pages },
    ws,
  );
  await expect(dialog).toContainText("Copy your request");
  await expect(button("Apply selected (1)")).toBeDisabled();
  expect((await read()).pages).toEqual(d.pages);
});

test("the whole dashboard option explains automatic saving before sending", async ({ app, page }) => {
  const { d, ws, read } = await setup(app);
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Change it in words" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("including notes, chart filters");
  await expect(dialog).toContainText("saves the revised dashboard automatically");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await read()).toEqual(d);
  expect(app.ai.asked).toEqual([]);
});
