import type { Page } from "@playwright/test";
import type { Conversation } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
const fence = (language: string, body: string) => ["```" + language, body, "```"].join("\n");

async function ask(app: Stage, page: Page, prompt: string, text: string) {
  const ws = await app.workspace("Workshop");
  const c = (await app.call("conversations.create", { title: prompt }, ws)) as Conversation;
  app.ai.turns.push({ when: prompt, steps: [() => ({ text })] });
  await app.open(page, "/chat/" + c.id, ws);
  const message = page.getByRole("textbox", { name: /Message/ }).last();
  await message.fill(prompt);
  await message.press("Enter");
  await expect(page.getByText("Source", { exact: true }).first()).toBeVisible({ timeout: 15000 });
}

test("a text-only assistant reply becomes a chart with explorable and downloadable data", async ({
  app,
  page,
}, info) => {
  await ask(
    app,
    page,
    "Compare the last four weeks",
    "Referrals led in the final week.\n\n" +
      fence(
        "chart",
        "type: bar\ntitle: New clients by channel\nunit: clients\nWeek,Referral,Search\n1 Jun,7,4\n8 Jun,4,7\n15 Jun,9,6\n22 Jun,12,5",
      ),
  );
  await expect(page.getByRole("heading", { name: /New clients by channel/ })).toBeVisible();
  await expect(page.getByRole("figure").first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("generated.png") });
  await page.getByText("Source", { exact: true }).click();
  await expect(page.locator("pre")).toContainText("22 Jun,12,5");
  await page.getByText("Source", { exact: true }).click();
  await page.getByRole("radio", { name: "Data", exact: true }).click();
  await expect(page.getByText("15 Jun", { exact: true }).first()).toBeVisible();
  const got = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download CSV" }).click();
  expect((await got).suggestedFilename()).toMatch(/\.csv$/);
});
test("flowcharts and inert HTML retain the source without loading outside data", async ({
  app,
  page,
}, info) => {
  let loaded = false;
  await page.route("https://outside.invalid/**", (r) => {
    loaded = true;
    return r.abort();
  });
  await ask(
    app,
    page,
    "Map the application review",
    fence(
      "mermaid",
      "flowchart LR\n  A[New role] --> B{Meets brief?}\n  B -->|Yes| C[Draft application]\n  B -->|No| D[Save reason]",
    ) +
      "\n\n" +
      fence(
        "html",
        '<h2>Application checklist</h2><ol><li>Check availability</li></ol><script>document.title="Injected"</script><img src="https://outside.invalid/a"><iframe src="https://outside.invalid/b"></iframe><form><input autofocus></form>',
      ),
  );
  await expect(page.getByText("Source", { exact: true })).toHaveCount(2);
  await expect(page.getByRole("heading", { name: "Application checklist" })).toBeVisible();
  await expect(page.getByText("New role", { exact: true }).first()).toBeVisible();
  await expect(page.getByText("Reading mode hides scripts, forms and outside content.")).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Pin to dashboard" })).toHaveCount(0);
  await expect(page).not.toHaveTitle("Injected");
  expect(loaded).toBe(false);
  await page.getByRole("heading", { name: "Flow diagram" }).scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("flow.png") });
});
const examples = {
  gantt:
    "Work,Start,End,Owner\nResearch,2026-06-01,2026-06-03,Sam\nReview,2026-06-03,2026-06-05,Kay\nDelivery,2026-06-06,2026-06-09,Kay",
  sankey: "From,To,Leads\nPartners,Qualified,28\nInbound,Qualified,17\nQualified,Demo,30\nQualified,Later,15",
  candlestick:
    "Day,Open,High,Low,Close\n2026-06-02,30,40,25,37\n2026-06-03,37,40,33,34\n2026-06-04,34,42,32,40",
  gauge: "Assigned,Capacity\n38,50",
  heatmap: "Day,Calls\nMon,2\nTue,5\nWed,0\nThu,6\nFri,11",
  scatter: "Hours,Orders,Group\n3,20,A\n5,28,B\n6,32,B\n2,9,A",
  line: "Month,Costs\nMay,400\nJune,395",
  area: "stacked: true\nMonth,Clients,Leads\nMay,5,4\nJune,6,9",
  pie: "Channel,Calls\nSocial,9\nOrganic,5",
  funnel: "Stage,Count\nCalled,25\nMet,12\nOrdered,7",
  radar: "Area,North,South\nSales,9,7\nService,7,6\nReach,8,6\nQuality,7,10",
};
for (const [kind, data] of Object.entries(examples))
  test("inspect " + kind + " inside a reply", async ({ app, page }, info) => {
    await ask(
      app,
      page,
      "Visual review for " + kind,
      fence("chart", "type: " + kind + "\ntitle: June overview\n" + data),
    );
    await expect(page.getByRole("heading", { name: "June overview" })).toBeVisible();
    if (["gantt", "sankey", "candlestick", "scatter", "radar", "area"].includes(kind)) {
      await expect(page.getByRole("main").locator('svg:not([class*="lucide"])').first()).toBeVisible();
    }
    await page.screenshot({ path: info.outputPath(kind + ".png") });
    const dataView = page.getByRole("button", { name: "View data", exact: true });
    if (!["pie", "line"].includes(kind)) {
      await dataView.click();
      await expect(page.getByRole("button", { name: "Download CSV" })).toBeVisible();
    }
    await page.getByRole("button", { name: "Pin to dashboard" }).click();
    const pin = page.getByRole("dialog", { name: "Pin to dashboard" });
    await expect(pin.getByLabel("Title")).toHaveValue("June overview");
    await pin.getByLabel("Dashboard name").fill("Private preview");
    await expect(pin.getByRole("button", { name: "Create and open" })).toBeEnabled();
    await pin.getByRole("button", { name: "Cancel" }).click();
  });
