import type { Dashboard, Summary } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";

const desktop = "http://tauri.localhost";
async function shop(app: Stage) {
  const ws = await app.workspace("Printing workshop");
  const { to: day } = (await app.call("money.summary", {}, ws)) as Summary;
  await app.call(
    "money.expense_record",
    {
      description: "Recycled card stock",
      amount_minor: 245050,
      currency: "INR",
      spent_on: day,
    },
    ws,
  );
  app.ai.asked = [];
  return { ws, day };
}

test("desktop report requests open dated records, preserve edits and stop at a chat draft", async ({
  app,
  page,
}, info) => {
  const { ws, day } = await shop(app);
  const start = Date.parse(day + "T10:30:00+05:30");
  const add = (type: string, fields: Record<string, unknown>) =>
    app.call("objects.create", { type, fields }, ws);
  await add("appointment", { title: "Catalogue review", location: "Sample room", starts_at: start });
  await add("appointment", { title: "Monday proofs", starts_at: start + 86400000 });
  await add("commitment", { title: "Check ink supply", due_on: day });
  await add("evidence", { title: "Supplier price sheet", kind: "document" });
  await add("evidence", { title: "Service manual", kind: "document" });
  await app.call("tasks.create", { title: "Check new packaging" }, ws);
  const operations: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const { op } = JSON.parse(String(payload));
      if (op) operations.push(op);
    }),
  );
  await desktopComputers(page, app, ws, []);
  await page.goto(desktop + "/dashboards");
  const panel = page.getByRole("region", { name: "Reports and briefings" });
  const choose = (name: string) => panel.getByRole("button", { name, exact: true }).click();
  const request = panel.getByLabel("Request for your AI");
  const open = panel.getByRole("button", { name: "Open as draft" });
  await choose("Business figures");
  await expect(panel).toContainText("to " + day);
  await panel.getByRole("button", { name: /Expenses.*2,450\.50/ }).click();
  const behind = page.getByRole("dialog", { name: /Expenses/ });
  await expect(behind).toContainText("Recycled card stock");
  await page.keyboard.press("Escape");
  await expect(behind).toHaveCount(0);
  await choose("Plan my day");
  await expect(panel).toContainText("Check ink supply");
  const appt = panel.getByRole("button", { name: /Catalogue review/ });
  await expect(appt).toContainText("10:30");
  await expect(panel).not.toContainText("Monday proofs");
  await appt.click();
  await expect(page.getByRole("region", { name: "Details" })).toContainText("Sample room");
  await page.keyboard.press("Escape");
  await choose("Meeting briefing");
  await expect(panel).toContainText("Monday proofs");
  await expect(open).toBeDisabled();
  await panel.getByLabel(/Who are you meeting/).fill("Review next month’s catalogue with the printer.");
  const edited = (await request.inputValue()) + "\nCheck paper availability.";
  await request.fill(edited);
  await choose("Status update");
  await expect(panel).toContainText("Check new packaging");
  await expect(open).toBeDisabled();
  await expect(request).toHaveValue(/finished work/);
  await choose("Deep research");
  await expect(panel).toContainText("Supplier price sheet");
  await expect(panel).toContainText("Service manual");
  await panel.getByRole("searchbox", { name: "Search saved evidence" }).fill("Supplier");
  await expect(panel).not.toContainText("Service manual");
  await expect(panel).toContainText("Supplier price sheet");
  await expect(panel).toContainText("No web search has run");
  await expect(request).toHaveValue(/independent original sources/);
  await expect(open).toBeDisabled();
  await choose("Meeting briefing");
  await expect(request).toHaveValue(edited);
  await page.screenshot({ path: info.outputPath("meeting-brief.png") });
  await open.click();
  const box = page.locator("textarea[data-message]").last();
  await expect(box).toHaveValue("Review next month’s catalogue with the printer.\n\n" + edited);
  await expect(box).not.toHaveValue(/Sample room|Monday proofs|Supplier price sheet/);
  await expect(page).toHaveURL(desktop + "/chat/new");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  await nav.getByRole("button", { name: "Tools", exact: true }).click();
  await nav.getByRole("link", { name: "Dashboards", exact: true }).click();
  await choose("Plan my day");
  await open.click();
  await expect(page.getByText("Your current draft is unchanged.")).toBeVisible();
  await expect(box).toHaveValue(/Check paper availability/);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("dashboards.list", {}, ws)).toEqual([]);
  expect(
    operations.filter((op) =>
      /^(messages.send|agents.ask|dashboards.draft|briefings.today|playbooks.install|routines.create|workflows.run)$/.test(
        op,
      ),
    ),
  ).toEqual([]);
  expect(app.ai.asked).toEqual([]);
});

test("the owner can add verified amounts to a report without replacing a title or saving on preview", async ({
  page,
  app,
}) => {
  const { ws, day } = await shop(app);
  const board = (await app.call("dashboards.from_template", { template: "money" }, ws)) as Dashboard;
  const read = () => app.call("dashboards.get", { id: board.id }, ws) as Promise<Dashboard>;
  await desktopComputers(page, app, ws, []);
  await page.goto(desktop + "/dashboards/" + board.id);
  await page.getByRole("button", { name: "Add report" }).click();
  const editor = page.getByRole("dialog", { name: "Add report" });
  const title = editor.getByLabel("Report title");
  const body = editor.getByLabel("Report source");
  await title.fill("Workshop costs");
  await editor.getByRole("button", { name: "Business figures" }).click();
  await expect(title).toHaveValue("Workshop costs");
  await expect(body).not.toHaveValue(/2,450/);
  await editor.getByRole("button", { name: "Insert these figures in the report" }).click();
  await expect(body).toHaveValue(/Expenses · ₹2,450\.50/);
  await expect(body).not.toHaveValue(/Recycled card stock/);
  await body.fill((await body.inputValue()) + "\n\nConfirm the paper price.");
  await expect(editor.getByRole("button", { name: "Business figures" })).toHaveCount(0);
  await editor.getByRole("button", { name: "Preview report" }).click();
  await expect(editor.frameLocator("iframe").locator("body")).toContainText("to " + day);
  expect((await read()).version).toBe(board.version);
  await editor.getByRole("button", { name: "Save report" }).click();
  const report = page.getByRole("region", { name: "Report page" }).frameLocator("iframe");
  await expect(report.locator("body")).toContainText("Confirm the paper price.");
  await expect(report.locator("body")).toContainText("₹2,450.50");
  expect((await read()).version).toBe(board.version + 1);
  expect(app.ai.asked).toEqual([]);
});

test("Hindi starters fit a narrow desktop window with a saved dashboard and no source records", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("कागज़ की दुकान");
  await app.call("dashboards.from_template", { template: "sales" }, ws);
  await desktopComputers(page, app, ws, []);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(desktop + "/dashboards");
  const panel = page.getByRole("region", { name: "रिपोर्ट और ज़रूरी जानकारी" });
  for (const name of [
    "कारोबार के आँकड़े",
    "आज की योजना बनाएँ",
    "मुलाकात की तैयारी",
    "काम की स्थिति",
    "गहराई से खोजबीन",
  ]) {
    const button = panel.getByRole("button", { name, exact: true });
    await button.click();
    await expect(panel.getByLabel("अपने AI से अनुरोध")).toHaveValue(/लिंक और तारीख/);
    expect(
      await panel.evaluate(
        (el) => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= innerWidth,
      ),
    ).toBe(true);
  }
  await expect(panel).toContainText("कोई रिकॉर्ड नहीं मिला");
  await expect(panel).toContainText("अभी वेब पर खोज नहीं की गई है");
  const open = panel.getByRole("button", { name: "ड्राफ़्ट में खोलें" });
  await expect(open).toBeDisabled();
  await panel.getByLabel(/क्या फ़ैसला लेना है/).fill("जयपुर के दो कागज़ आपूर्तिकर्ताओं के दाम जाँचें।");
  await page.screenshot({ path: info.outputPath("research-hi.png") });
  await open.click();
  await expect(page.locator("textarea[data-message]").last()).toHaveValue(/जयपुर.*\n\nगहराई से खोजबीन/);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});
