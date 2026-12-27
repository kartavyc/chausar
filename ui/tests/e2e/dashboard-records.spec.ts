import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Partnerships");
  await app.call(
    "objects.type_save",
    {
      name: "sponsor",
      title: "Sponsor",
      plural: "Sponsors",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "city", title: "City", kind: "text" },
        { key: "note", title: "Private note", kind: "text" },
      ],
    },
    ws,
  );
  for (const name of ["Mint Studio", "Pine Studio", "Jet"]) {
    await app.call(
      "objects.create",
      { type: "sponsor", fields: { name, city: "Pune", note: "Never show this" } },
      ws,
    );
  }
  return ws;
}

test("a live dashboard table follows incoming records and edits with the original search intact", async ({
  app,
  page,
}, info) => {
  const ws = await setup(app);
  await app.open(page, "/records?type=sponsor&q=Studio", ws);
  await page.getByRole("button", { name: "Add live table" }).click();
  const pin = page.getByRole("dialog", { name: "Add live table" });
  await pin.getByRole("checkbox", { name: "City" }).check();
  await expect(pin).toContainText("Matching records: 2");
  await pin.getByLabel("Dashboard name").fill("Sponsor leads");
  await page.screenshot({ path: info.outputPath("add-records.png"), animations: "disabled" });
  await pin.getByRole("button", { name: "Create and open" }).click();
  const widget = page.getByRole("region", { name: "Sponsors" });
  await expect(widget).toContainText("Pune");
  await expect(widget).not.toContainText("Never show this");
  await expect(widget).not.toContainText("Jet");
  await app.call("objects.create", { type: "sponsor", fields: { name: "Light Studio", city: "Kochi" } }, ws);
  await expect(widget).toContainText("Light Studio");
  await page.screenshot({ path: info.outputPath("live-table.png"), animations: "disabled" });
  await widget.getByText("Light Studio").click();
  await page.getByRole("button", { name: "Change", exact: true }).click();
  const record = page.getByRole("dialog", { name: "Change this sponsor" });
  await record.getByLabel("City").fill("Jaipur");
  await record.getByRole("button", { name: "Save", exact: true }).click();
  await expect(record).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(widget).toContainText("Jaipur");
  await page.reload();
  await expect(widget).toContainText("Jaipur");
  await widget.getByRole("button", { name: "About Sponsors" }).click();
  await page.getByRole("menuitem", { name: "Edit live table" }).click();
  const modify = page.getByRole("dialog", { name: "Edit live table" });
  await expect(modify.getByRole("checkbox", { name: "City" })).toBeChecked();
  await modify.getByRole("checkbox", { name: "City" }).uncheck();
  await modify.getByRole("button", { name: "Save", exact: true }).click();
  await expect(modify).toBeHidden();
  await expect(widget).toContainText("Light Studio");
  await expect(widget).not.toContainText("Jaipur");
  await expect(widget).not.toContainText("Jet");
  await page.getByRole("button", { name: "Full screen", exact: true }).click();
  const full = page.getByRole("dialog").filter({ hasText: "Light Studio" });
  await expect(full).toBeVisible();
  await expect(full.getByRole("button", { name: "Add a sponsor" })).toHaveCount(0);
  await full.getByRole("button", { name: "End presentation" }).click();
  await page.setViewportSize({ width: 390, height: 760 });
  await expect(widget.getByRole("button", { name: "Open in Records" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("mobile.png"), animations: "disabled" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await widget.getByRole("button", { name: "Open in Records" }).click();
  await expect(page).toHaveURL(/records.*type=sponsor.*q=Studio/);
  await expect(page.getByRole("table").first()).toContainText("Light Studio");
});

test("adding a table respects the chosen page and a stale editor cannot overwrite newer work", async ({
  app,
  page,
}) => {
  const ws = await setup(app);
  const dashboard = (await app.call(
    "dashboards.save",
    {
      title: "Daily work",
      pages: [
        { title: "Today", widgets: [{ kind: "text", title: "Greeting", options: { text: "Before" } }] },
        {
          title: "Later",
          widgets: [{ kind: "text", title: "Queue", options: { text: "Retain this note" } }],
        },
      ],
    },
    ws,
  )) as import("../../src/contracts").Dashboard;
  await app.open(page, "/records?type=sponsor", ws);
  await page.getByRole("button", { name: "Add live table" }).click();
  const pin = page.getByRole("dialog", { name: "Add live table" });
  await pin.getByRole("combobox", { name: "Destination" }).click();
  await page.getByRole("option", { name: "Daily work" }).click();
  await pin.getByRole("combobox", { name: "Page" }).click();
  await page.getByRole("option", { name: "Later" }).click();
  await pin.getByRole("button", { name: "Pin and open" }).click();
  const widget = page.getByRole("region", { name: "Sponsors" });
  await expect(widget).toContainText("Mint Studio");
  await expect(page.getByText("Retain this note")).toBeVisible();
  await widget.getByRole("button", { name: "About Sponsors" }).click();
  await page.getByRole("menuitem", { name: "Edit live table" }).click();
  const edit = page.getByRole("dialog", { name: "Edit live table" });
  await edit.getByLabel("Title").fill("My edit");
  const saved = (await app.call("dashboards.get", { id: dashboard.id }, ws)) as typeof dashboard;
  expect(saved.pages[0]?.widgets?.length).toBe(1);
  expect(saved.pages[1]?.widgets?.length).toBe(2);
  const changed = await app.call(
    "dashboards.save",
    { id: saved.id, version: saved.version, title: "New owner edit", pages: saved.pages },
    ws,
  );
  await expect(edit).toContainText("The dashboard changed");
  await expect(edit.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
  expect(await app.call("dashboards.get", { id: saved.id }, ws)).toEqual(changed);
});
