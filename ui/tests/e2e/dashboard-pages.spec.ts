import type { Dashboard } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function records(app: Stage) {
  const ws = await app.workspace("Workshops");
  await app.call(
    "objects.type_save",
    {
      name: "workshop",
      title: "Workshop",
      plural: "Workshops",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "city", title: "City", kind: "text" },
        { key: "notes", title: "Notes", kind: "text" },
      ],
    },
    ws,
  );
  const add = (name: string, city: string) =>
    app.call(
      "objects.create",
      { type: "workshop", fields: { name, city, notes: "Hidden workshop notes" } },
      ws,
    );
  await add("June pottery", "Pune");
  await add("June carving", "Pune");
  await add("June weaving", "Kochi");
  await add("July pottery", "Pune");
  return { ws, add };
}

test("build a filtered page, reopen it and keep the selected group when counts change order", async ({
  app,
  page,
}, info) => {
  const { ws, add } = await records(app);
  await app.open(page, "/dashboards", ws);
  await page.getByRole("button", { name: "New dashboard" }).click();
  await page.getByRole("menuitem", { name: "Dashboard from records" }).click();
  const builder = page.getByRole("dialog", { name: "Dashboard from records" });
  await builder.getByRole("combobox", { name: "Record type" }).click();
  await page.getByRole("option", { name: "Workshops" }).click();
  await builder.getByLabel("Dashboard name").fill("June classes");
  await builder.getByRole("combobox", { name: "Group by" }).click();
  await page.getByRole("option", { name: "City" }).click();
  await expect(builder).toContainText("Matching records: 4");
  await builder.getByRole("button", { name: "Add a filter" }).click();
  const filter = page.getByRole("dialog", { name: "Add a filter" });
  await filter.getByRole("combobox", { name: "Filter by" }).click();
  await page.getByRole("option", { name: "Name", exact: true }).click();
  await filter.getByLabel("Value").fill("June");
  await filter.getByRole("button", { name: "Add filter" }).click();
  await expect(builder).toContainText("Matching records: 3");
  expect(await app.call("dashboards.list", {}, ws)).toEqual([]);
  await page.screenshot({ path: info.outputPath("preview.png") });
  await builder.getByRole("button", { name: "Create and open" }).evaluate((el) => {
    (el as HTMLButtonElement).click();
    (el as HTMLButtonElement).click();
  });
  const total = page.getByRole("region", { name: "Total Workshops", exact: true, includeHidden: true });
  await expect(total).toContainText("3");
  const all = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  expect(all).toHaveLength(1);
  const [board] = all;
  const path = "/dashboards/" + board!.id;
  expect(board!.pages[0]!.widgets?.map((w) => w.kind)).toEqual(["stat", "bar", "records"]);
  expect(JSON.stringify(board)).not.toContain("June pottery");
  await page.goto(app.url + "/dashboards");
  await page.getByRole("link", { name: /June classes/ }).click();
  await expect(page).toHaveURL(app.url + path);
  const table = page.getByRole("region", { name: "Workshops", exact: true });
  await expect(table).toContainText("June pottery");
  await expect(table).not.toContainText(/July|Hidden workshop notes/);
  await total.getByRole("button", { name: "See source records" }).click();
  const source = page.getByRole("dialog", { name: "Total Workshops" });
  await expect(source.getByRole("listitem")).toHaveCount(3);
  await expect(source).not.toContainText("July pottery");
  await source.getByRole("button", { name: "Close" }).click();
  const chart = page.getByRole("region", { name: "Workshops by City" });
  await chart.getByRole("button", { name: "See the numbers and records" }).click();
  const drill = page.getByRole("dialog", { name: "Workshops by City" });
  await drill.getByRole("button", { name: "Kochi" }).click();
  await expect(drill).toContainText("June weaving");
  await add("June printing", "Kochi");
  await add("June painting", "Kochi");
  await expect(total).toContainText("5");
  await expect(drill).toContainText("Matching records: 3");
  await expect(drill).toContainText("June painting");
  await expect(drill).not.toContainText("June carving");
  await drill.getByRole("button", { name: "Back to all" }).click();
  await expect(drill.getByRole("listitem").first()).toContainText("Kochi");
  await drill.getByRole("button", { name: "Pune" }).click();
  await expect(drill).toContainText("June carving");
  await expect(drill).not.toContainText("July pottery");
  await drill.getByRole("button", { name: "June carving", exact: true }).click();
  await expect(page.getByText("Hidden workshop notes")).toBeVisible();
  const { html } = (await app.call("dashboards.export", { id: board!.id }, ws)) as { html: string };
  expect(html).toContain("Kochi");
  expect(html).not.toMatch(/June (pottery|carving)|Hidden workshop notes/);
});

async function report(app: Stage, ws: string, body: string, format = "html") {
  const base = (await app.call(
    "dashboards.save",
    {
      title: "Planning",
      pages: [
        { title: "Intro", widgets: [{ kind: "text", title: "Goals", options: { text: "Plan workshops" } }] },
      ],
    },
    ws,
  )) as Dashboard;
  const d = (await app.call(
    "dashboards.report_save",
    { id: base.id, version: base.version, title: "Seats", format, body },
    ws,
  )) as Dashboard;
  return { d, path: "/dashboards/" + d.id + "?page=" + d.pages[1]!.id };
}

test("a paired viewer explores inert table text without opening links, changing access or replacing the report", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Reading room");
  const body =
    '<table><tr><th>Class</th><th>Seats</th></tr><tr><td onclick="alert(1)">Pottery &amp; clay</td><td>10</td></tr><tr><td>&lt;img src="/api/trap"&gt; &lt;script&gt;alert(1)&lt;/script&gt;</td><td>2</td></tr></table>';
  const { d, path } = await report(app, ws, body);
  for (const unsafe of [
    '<img src="/api/trap">',
    '<script>fetch("/api/trap")</script>',
    '<form action="/api/trap"><button>Grant</button></form>',
    '<meta http-equiv="refresh" content="0;url=/api/trap"><p>Read</p>',
  ]) {
    await expect(
      app.call("dashboards.report_preview", { format: "html", body: unsafe }, ws),
    ).rejects.toThrow();
  }
  const name = "Reading display";
  const { code } = (await app.call("devices.pair_start", { name, role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const attempts: string[] = [];
  await page.route("**/api/trap", async (route) => {
    attempts.push(route.request().url());
    await route.abort();
  });
  page.on("dialog", async (dialog) => {
    attempts.push(dialog.message());
    await dialog.dismiss();
  });
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + path);
  const frame = page.locator("iframe");
  await expect(frame).toHaveAttribute("sandbox", "");
  const first = frame.contentFrame().getByText("Pottery & clay");
  await expect(first).not.toHaveAttribute("onclick");
  await first.click();
  await first.evaluate((el) => (el.dataset.test = "still here"));
  await expect(
    page.getByRole("button", { name: /Add live page|Arrange|Add report|Edit report|Remove report/ }),
  ).toHaveCount(0);
  await page.getByRole("button", { name: "Explore tables" }).click();
  const dialog = page.getByRole("dialog", { name: "Explore tables" });
  const table = dialog.getByRole("table");
  await expect(table.locator("img,script,a,form,[onclick],iframe")).toHaveCount(0);
  await table.getByRole("button", { name: "Seats" }).click();
  await expect(table.getByRole("row").nth(1)).toContainText('<img src="/api/trap">');
  await dialog.getByRole("searchbox").fill("CLAY");
  await expect(table.getByRole("row")).toHaveCount(2);
  await table.getByText("Pottery & clay").click();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(first).toHaveAttribute("data-test", "still here");
  expect(attempts).toEqual([]);
  expect(await app.call("dashboards.get", { id: d.id }, ws)).toEqual(d);
});

test("Hindi phone adds a live page alongside Markdown and reopens both pages", async ({
  app,
  page,
}, info) => {
  const { ws } = await records(app);
  const body = "| शहर | सीटें |\n| --- | --- |\n| पुणे | 7 |\n| कोच्चि | 3 |";
  const { d, path } = await report(app, ws, body, "markdown");
  await page.setViewportSize({ width: 360, height: 780 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "तालिकाएँ देखें" }).click();
  const reader = page.getByRole("dialog", { name: "तालिकाएँ देखें" });
  await reader.getByRole("searchbox", { name: "इस तालिका में खोजें" }).fill("पुणे");
  await expect(reader.getByRole("table")).not.toContainText("कोच्चि");
  await expect(reader.getByRole("table")).toContainText("पुणे");
  await page.screenshot({ path: info.outputPath("hindi-table.png") });
  await reader.getByRole("button").first().click();
  await page.getByRole("button", { name: "लाइव पेज जोड़ें" }).click();
  const dialog = page.getByRole("dialog", { name: "लाइव पेज जोड़ें" });
  await dialog.getByRole("combobox", { name: "रिकॉर्ड का प्रकार" }).click();
  await page.getByRole("option", { name: "Workshops" }).click();
  await dialog.getByLabel("पन्ने का नाम").fill("नई कक्षाएँ");
  await expect(dialog).toContainText("मिलते रिकॉर्ड: 4");
  await page.screenshot({ path: info.outputPath("hindi-builder.png") });
  await dialog.getByRole("button", { name: "पेज सहेजें" }).click();
  const total = page.getByRole("region", { name: "कुल Workshops" });
  await expect(total).toContainText("4");
  await page.reload();
  await expect(total).toContainText("4");
  await expect(page.getByRole("region", { name: "Workshops", exact: true })).toContainText("June carving");
  await page.screenshot({ path: info.outputPath("hindi-page.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  const saved = (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  expect(saved.pages[1]).toEqual(d.pages[1]);
  expect(saved.pages[2]?.title).toBe("नई कक्षाएँ");
  await page.goto(app.url + path);
  await expect(page.frameLocator("iframe").getByRole("table")).toContainText("कोच्चि");
});

test("a changed report closes its old table and a stale live page cannot overwrite the newer version", async ({
  app,
  page,
}) => {
  const { ws } = await records(app);
  const { d, path } = await report(
    app,
    ws,
    "<table><tr><th>Name</th></tr><tr><td>First class</td></tr></table>" +
      "<table><caption>Next class</caption><tr><th>Name</th></tr><tr><td>Second class</td></tr></table>",
  );
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Explore tables" }).click();
  const explorer = page.getByRole("dialog", { name: "Explore tables" });
  await explorer.getByRole("searchbox").fill("First");
  await explorer.getByRole("combobox", { name: "Report table" }).click();
  await page.getByRole("option", { name: "Next class" }).click();
  await expect(explorer.getByRole("table")).toContainText("Second class");
  const revised = (await app.call(
    "dashboards.report_save",
    {
      id: d.id,
      version: d.version,
      page: d.pages[1]!.id,
      title: "Classes",
      format: "markdown",
      body: "## New plan",
    },
    ws,
  )) as Dashboard;
  await expect(explorer).toHaveCount(0);
  await expect(page.frameLocator("iframe").getByText("New plan")).toBeVisible();
  await expect(page.getByRole("button", { name: "Explore tables" })).toHaveCount(0);
  await page.getByRole("button", { name: "Add live page" }).click();
  const dialog = page.getByRole("dialog", { name: "Add live page" });
  await dialog.getByRole("combobox", { name: "Record type" }).click();
  await page.getByRole("option", { name: "Workshops" }).click();
  const save = dialog.getByRole("button", { name: "Save page" });
  await expect(save).toBeEnabled();
  const latest = await app.call(
    "dashboards.save",
    { id: d.id, version: revised.version, title: "New title", pages: revised.pages },
    ws,
  );
  await expect(dialog.getByRole("alert")).toContainText("changed");
  await expect(save).toBeDisabled();
  expect(await app.call("dashboards.get", { id: d.id }, ws)).toEqual(latest);
});

test("source records can be paged even when the live table shows only the newest 25", async ({
  app,
  page,
}) => {
  const { ws, add } = await records(app);
  for (let i = 0; i < 49; i++) await add("Printmaking " + i, "Pune");
  const { path } = await report(app, ws, "<p>Attendance</p>");
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Add live page" }).click();
  const builder = page.getByRole("dialog", { name: "Add live page" });
  await builder.getByRole("combobox", { name: "Record type" }).click();
  await page.getByRole("option", { name: "Workshops" }).click();
  await builder.getByRole("combobox", { name: "Group by" }).click();
  await page.getByRole("option", { name: "City" }).click();
  await builder.getByRole("button", { name: "Save page" }).click();
  await expect(page.getByRole("region", { name: "Workshops", exact: true })).toContainText("First 25 of 53");
  await page.getByRole("button", { name: "See the numbers and records" }).click();
  const drill = page.getByRole("dialog", { name: "Workshops by City" });
  await drill.getByRole("button", { name: "Pune" }).click();
  await expect(drill.getByRole("listitem")).toHaveCount(50);
  await drill.getByRole("button", { name: "Next" }).click();
  await expect(drill.getByRole("listitem")).toHaveCount(2);
  await expect(drill).toContainText("June pottery");
  await expect(drill).not.toContainText("June weaving");
  await drill.getByRole("button", { name: "Previous" }).click();
  await expect(drill.getByRole("listitem")).toHaveCount(50);
});

test("closed source sheets do not display cached records before a fresh read", async ({ app, page }) => {
  const { ws } = await records(app);
  const d = (await app.call(
    "dashboards.save",
    {
      title: "First check",
      pages: [
        {
          title: "Today",
          widgets: [
            {
              title: "All workshops",
              kind: "stat",
              query: { type: "workshop", measures: [{ fn: "count", as: "count" }] },
            },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  let hold = false;
  const pending: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const message = JSON.parse(String(raw));
      if (hold && message.op === "objects.query" && message.input?.type === "workshop")
        pending.push(() => server.send(raw));
      else server.send(raw);
    });
    server.onMessage((raw) => socket.send(raw));
  });
  await app.open(page, "/dashboards/" + d.id, ws);
  const see = page.getByRole("button", { name: "See source records" });
  const panel = page.getByRole("dialog", { name: "All workshops" });
  await see.click();
  await expect(panel).toContainText("June carving");
  await panel.getByRole("button", { name: "Close" }).click();
  await expect(panel).toHaveCount(0);
  hold = true;
  await see.click();
  await expect.poll(() => pending.length).toBeGreaterThan(0);
  await expect(panel.getByRole("listitem")).toHaveCount(0);
  hold = false;
  for (const release of pending) release();
  await expect(panel).toContainText("June carving");
});
