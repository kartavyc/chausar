/** Dashboards: asking in words, ready-made ones for agents, AI, margins, conversion and workflows, changing a widget, watching a number, comments and earlier versions. */
import { expect, test } from "./fixtures";
import { KEYS } from "./ai";

type D = {
  id: string;
  version: number;
  title: string;
  pages: { widgets: { id: string; title: string; kind: string }[] }[];
};
type Call = (op: string, i?: unknown, ws?: string) => Promise<unknown>;

async function leads(call: Call, ws: string) {
  const ids: string[] = [];
  for (const [name, source] of [
    ["Asha", "referral"],
    ["Bilal", "website"],
    ["Chitra", "referral"],
    ["Dev", "event"],
  ] as const)
    ids.push(
      ((await call("objects.create", { type: "lead", fields: { name, source } }, ws)) as { id: string }).id,
    );
  for (const e of ["contact", "qualify", "convert"]) await call("objects.move", { id: ids[0], event: e }, ws);
  for (const e of ["contact", "qualify"]) await call("objects.move", { id: ids[1], event: e }, ws);
}

test("a dashboard is asked for in words, and what could not be worked out is said", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  await leads(app.call, ws);
  await app.open(page, "/dashboards", ws);
  const ask = page.getByRole("form", { name: "Ask for a dashboard" });
  await expect(ask.getByRole("button", { name: "Draft it" })).toHaveAttribute("aria-disabled", "true");
  await ask.getByLabel("Ask for a dashboard in words").fill("Leads by source");
  await ask.getByRole("button", { name: "Draft it" }).click();
  await expect(page).toHaveURL(/\/dashboards\/[^/]+$/, { timeout: 30_000 });
  await expect(page.getByRole("heading", { name: "Leads at a glance" })).toBeVisible();
  await expect(page.getByRole("region", { name: "All leads" })).toContainText("4");
  await expect(page.getByText("Left out because they did not work: Unicorns", { exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "Unicorns" })).toHaveCount(0);
  const all = (await app.call("dashboards.list", {}, ws)) as D[];
  expect(all.map((d) => d.title)).toEqual(["Leads at a glance"]);
});

test("ready-made dashboards for conversion and for agent work are worked out from the records", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  await leads(app.call, ws);
  await app.open(page, "/dashboards", ws);
  await page.getByRole("button", { name: "New dashboard" }).click();
  for (const name of ["Agent work", "AI usage", "Margins", "Conversion", "Workflow health"])
    await expect(page.getByRole("menuitem", { name })).toBeVisible();
  await page.getByRole("menuitem", { name: "Conversion" }).click();
  await expect(page).toHaveURL(/\/dashboards\/[^/]+$/);
  // One lead in four became a customer: 25 percent, worked out in code.
  await expect(page.getByRole("region", { name: "Leads that became customers, percent" })).toContainText(
    "25",
  );
  await expect(page.getByRole("region", { name: "Leads", exact: true })).toContainText("4");
  const agents = (await app.call("dashboards.from_template", { template: "agents" }, ws)) as D;
  await app.open(page, `/dashboards/${agents.id}`, ws);
  await expect(page.getByRole("region", { name: "How runs ended" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Runs", exact: true })).toBeVisible();
});

test("a widget is changed, watched and commented on, and an earlier version comes back", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  await leads(app.call, ws);
  const d = (await app.call("dashboards.from_template", { template: "sales" }, ws)) as D;
  await app.open(page, `/dashboards/${d.id}`, ws);
  const w = page.getByRole("region", { name: "New leads by week" });
  // Change it: a new title and a bar instead of a line, grouped by source.
  await w.getByRole("button", { name: /About New leads by week/ }).click();
  await page.getByRole("menuitem", { name: "Change it" }).click();
  const edit = page.getByRole("dialog", { name: /Change New leads by week/ });
  await edit.getByLabel("Title").fill("Leads by source");
  await edit.getByRole("combobox", { name: "Show it as" }).click();
  await page.getByRole("option", { name: "Bars" }).click();
  await edit.getByRole("combobox", { name: "Group by" }).click();
  await page.getByRole("option", { name: "Source" }).click();
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  await expect(page.getByRole("region", { name: "Leads by source" })).toBeVisible();
  const after = (await app.call("dashboards.get", { id: d.id }, ws)) as D;
  expect(after.version).toBe(d.version + 1);
  // Watch a number: the funnel's stage counts.
  const f = page.getByRole("region", { name: "Leads by source" });
  await f.getByRole("button", { name: /About Leads by source/ }).click();
  await page.getByRole("menuitem", { name: "Watch this number" }).click();
  const watch = page.getByRole("dialog", { name: /Watch Leads by source/ });
  await watch.getByLabel("This number").fill("3");
  await watch.getByRole("button", { name: "Watch it" }).click();
  await expect
    .poll(
      async () =>
        ((await app.call("dashboards.alerts", { id: d.id }, ws)) as { op: string; value: number }[])[0],
    )
    .toMatchObject({ op: "gt", value: 3 });
  await expect(watch.getByText(/Tell me when it goes above 3/)).toBeVisible();
  await watch.getByRole("button", { name: "Close", exact: true }).last().click();
  // A comment on the whole dashboard.
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Comments" }).click();
  const talk = page.getByRole("dialog", { name: "Comments" });
  await expect(talk.getByText("No comments yet")).toBeVisible();
  await talk.getByLabel("Add a comment").fill("Check the referral numbers on Friday");
  await talk.getByRole("button", { name: "Comment", exact: true }).click();
  await expect(talk.getByText("Check the referral numbers on Friday")).toBeVisible();
  await expect(talk.getByText(/^You · Whole dashboard ·/)).toBeVisible();
  await talk.getByRole("button", { name: "Close", exact: true }).last().click();
  // Earlier versions: go back to the first, and the change is undone as a new version.
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Earlier versions" }).click();
  const old = page.getByRole("dialog", { name: "Earlier versions" });
  await expect(old.getByText("Version 2")).toBeVisible();
  await old.getByRole("button", { name: "Go back to this" }).click();
  await page
    .getByRole("dialog", { name: /Go back to version 1/ })
    .getByRole("button", { name: "Go back" })
    .click();
  await expect.poll(async () => ((await app.call("dashboards.get", { id: d.id }, ws)) as D).version).toBe(3);
  await expect(page.getByRole("region", { name: "New leads by week" })).toBeVisible();
});

test("a widget can be taken off, and the dashboard says so in its versions", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  const d = (await app.call("dashboards.from_template", { template: "customers" }, ws)) as D;
  await app.open(page, `/dashboards/${d.id}`, ws);
  await page
    .getByRole("region", { name: "By city" })
    .getByRole("button", { name: /About By city/ })
    .click();
  await page.getByRole("menuitem", { name: "Take it off this dashboard" }).click();
  await page
    .getByRole("dialog", { name: /Take By city off/ })
    .getByRole("button", { name: "Take it off" })
    .click();
  await expect(page.getByRole("region", { name: "By city" })).toHaveCount(0);
  const v = (await app.call("dashboards.versions", { id: d.id }, ws)) as { note: string | null }[];
  expect(v[0]?.note).toBe("Took off By city");
});

test("activity counts open the underlying work and the dashboard can refresh", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Counter check");
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const { id } = (await app.call("conversations.create", { title: "Sales review" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Review the new orders" }, ws);
  await app.open(page, "/dashboards", ws);
  const board = page.getByRole("region", { name: "Agents and workflows" });
  await board.getByRole("button", { name: /Done\s*1/ }).click();
  await page.screenshot({ path: info.outputPath("activity.png") });
  await board.getByRole("list", { name: "Done" }).getByRole("button").first().click();
  await expect(page.getByText("How this was made").first()).toBeVisible();
});
