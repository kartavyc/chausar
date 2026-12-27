import type { Dashboard } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function make(app: Stage) {
  const ws = await app.workspace("Launch desk");
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Campaign results",
      pages: [
        {
          title: "Overview",
          widgets: [{ title: "Owner", kind: "text", options: { text: "Regional marketing" } }],
        },
      ],
    },
    ws,
  )) as Dashboard;
  const read = () => app.call("dashboards.get", { id: d.id }, ws) as Promise<Dashboard>;
  const path = "/dashboards/" + d.id;
  return { d, ws, path, read };
}

const copy = [
  "## What changed this week",
  "Two referrals converted to trial classes. The weekend workshop brought in the most enquiries.",
  "### Where enquiries came from",
  "| Source | Enquiries | Trial classes |\n| --- | ---: | ---: |\n| Weekend workshop | 18 | 6 |\n| Parent referrals | 5 | 2 |\n| Newsletter | 7 | 1 |",
  "> Follow up with parents before Friday. Offer one evening session for students who cannot attend on weekends.",
  "### Next steps",
  "- Confirm the evening time with tutors.\n- Send the new worksheet to enrolled students.",
].join("\n\n");

test("a report stays a draft through preview, survives updates and opens in presentation and export", async ({
  app,
  page,
}, info) => {
  const { d, ws, path, read } = await make(app);
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Add report" }).click();
  const editor = page.getByRole("dialog", { name: "Add report" });
  const title = "Weekly review";
  await editor.getByLabel("Report title").fill(title);
  await editor.getByLabel("Report source").fill(copy);
  await editor.getByRole("button", { name: "Preview report" }).click();
  await expect(editor.frameLocator("iframe").getByRole("table")).toContainText("Weekend workshop");
  await expect(editor.getByText(/shared snapshots include it/)).toBeVisible();
  expect((await read()).version).toBe(d.version);
  await page.screenshot({ path: info.outputPath("review-report.png") });
  await editor.getByRole("button", { name: "Save report" }).click();
  const viewer = page.getByRole("region", { name: "Report page" });
  const frame = viewer.locator("iframe");
  await expect(frame).toHaveAttribute("sandbox", "");
  await expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
  await expect(frame.contentFrame().getByRole("table")).toContainText("Parent referrals");
  const loaded = await read();
  expect(loaded.version).toBe(d.version + 1);
  expect(loaded.pages[1]?.widgets?.[0]?.options).toMatchObject({ format: "markdown", body: copy });
  const list = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  expect(list.find((b) => b.id === d.id)!.pages[1]?.widgets?.[0]?.options).not.toHaveProperty("body");
  await expect(page.getByText(/Figures last checked/)).toHaveCount(0);
  await page.reload();
  await expect(frame.contentFrame().getByRole("table")).toBeVisible();
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: width === 390 ? 844 : 800 });
    await page.emulateMedia({ colorScheme: width === 390 ? "dark" : "light" });
    await expect(viewer.getByRole("heading", { name: title })).toBeVisible();
    // Wait for the narrow shell's page picker to replace the desktop tabs.
    if (width === 390)
      await expect(page.getByRole("combobox", { name: "Page", exact: true })).toHaveText(title);
    await expect
      .poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
      .toBeTruthy();
    await page.screenshot({ path: info.outputPath("report-" + width + ".png") });
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  // A fresh data response and a new board revision leave the same reading position in place.
  const doc = frame.contentFrame().locator("body");
  await doc.evaluate((el) => (el.dataset.check = "still reading"));
  await page.getByRole("button", { name: "Refresh dashboard" }).click();
  const relisted = list.find((b) => b.id === d.id)!;
  await app.call(
    "dashboards.save",
    { id: d.id, version: loaded.version, title: "Autumn results", pages: relisted.pages },
    ws,
  );
  await expect(viewer.getByText(/Version 3/)).toBeVisible();
  await expect(doc).toHaveAttribute("data-check", "still reading");
  await page.getByRole("button", { name: "Full screen" }).click();
  const show = page.getByRole("dialog", { name: "Dashboard presentation" });
  await expect(show.frameLocator("iframe").getByText("Where enquiries came from")).toBeVisible();
  await show.getByRole("button", { name: "End presentation" }).click();
  const preview = (await app.call("dashboards.publish_preview", { id: d.id, protection: "week" }, ws)) as {
    html: string;
  };
  expect(preview.html).toContain("Parent referrals");
  const download = (await app.call("dashboards.export", { id: d.id }, ws)) as { html: string };
  expect(download.html).toContain("Parent referrals");
  expect(download.html).not.toContain("## What changed this week");
  await page.getByRole("button", { name: "Arrange", exact: true }).click();
  const arrange = page.getByRole("dialog", { name: "Arrange dashboard" });
  await expect(arrange.getByLabel("Page name")).toBeDisabled();
  await expect(arrange.getByRole("button", { name: "Add note" })).toBeDisabled();
});

test("unsafe markup cannot reach a preview, and editing, deleting and cancelling respect the selected page", async ({
  app,
  page,
}) => {
  const { ws, path, read } = await make(app);
  const attempts: string[] = [];
  await page.route("https://trap.invalid/**", async (route) => {
    attempts.push(route.request().url());
    await route.abort();
  });
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Add report" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("radio", { name: "HTML" }).click();
  await dialog.getByLabel("Report title").fill("Allocation");
  const source = dialog.getByLabel("Report source");
  const preview = dialog.getByRole("button", { name: "Preview report" });
  await source.fill('<h2>Read me</h2><img src="https://trap.invalid/x"><script>alert(0)</script>');
  await preview.click();
  await expect(dialog.getByText(/Remove links/)).toBeVisible();
  await expect(dialog.locator("iframe")).toHaveCount(0);
  await expect(source).toHaveValue(/trap.invalid/);
  expect(attempts).toEqual([]);
  const html = "<h2>Two cohorts</h2><p>Four seats remain.</p>";
  await source.fill(html);
  await preview.click();
  await expect(dialog.frameLocator("iframe").getByRole("heading")).toHaveText("Two cohorts");
  await dialog.getByRole("button", { name: "Source", exact: true }).click();
  await expect(source).toHaveValue(html);
  await source.fill(html.replace("Four", "Three"));
  await expect(dialog.getByRole("button", { name: "Save report" })).toHaveCount(0);
  await preview.click();
  await dialog.getByRole("button", { name: "Save report" }).click();
  const viewer = page.getByRole("region", { name: "Report page" });
  await expect(viewer.frameLocator("iframe").getByText("Three seats remain.")).toBeVisible();
  const first = await read();
  await viewer.getByRole("button", { name: "Edit report" }).click();
  await expect(source).toHaveValue(html.replace("Four", "Three"));
  await source.fill(html.replace("Four", "Two"));
  await preview.click();
  await dialog.getByRole("button", { name: "Save report" }).click();
  await expect(viewer.frameLocator("iframe").getByText("Two seats remain.")).toBeVisible();
  expect((await read()).pages[1]?.id).toBe(first.pages[1]?.id);
  await viewer.getByRole("button", { name: "Remove report" }).click();
  await page.getByRole("button", { name: "Cancel" }).click();
  expect((await read()).pages).toHaveLength(2);
  await viewer.getByRole("button", { name: "Remove report" }).click();
  await page.getByRole("button", { name: "Remove report", exact: true }).click();
  await expect(viewer).toHaveCount(0);
  expect((await read()).pages).toEqual([first.pages[0]]);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Earlier versions" }).click();
  const versions = page.getByRole("dialog", { name: "Earlier versions" });
  await versions.getByRole("button", { name: "Go back to this" }).first().click();
  await page
    .getByRole("dialog", { name: /Go back to version 3/ })
    .getByRole("button", { name: "Go back" })
    .click();
  await expect.poll(async () => (await read()).version).toBe(5);
  await page.getByRole("radio", { name: "Allocation" }).click();
  await expect(viewer.frameLocator("iframe").getByText("Two seats remain.")).toBeVisible();
});

test("an intervening edit keeps the unsaved source and a viewer can read but cannot edit", async ({
  app,
  page,
}) => {
  const { ws, path, read, d } = await make(app);
  const args = { id: d.id, version: d.version, format: "markdown", body: copy, title: "Weekly review" };
  const board = (await app.call("dashboards.report_save", args, ws)) as Dashboard;
  const target = path + "?page=" + board.pages[1]!.id;
  await app.open(page, target, ws);
  await page.getByRole("button", { name: "Edit report" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Report source").fill("My unsaved work");
  await dialog.getByRole("button", { name: "Preview report" }).click();
  await expect(dialog.frameLocator("iframe").getByText("My unsaved work")).toBeVisible();
  await app.call(
    "dashboards.report_save",
    { ...args, page: board.pages[1]!.id, version: board.version, body: "Current edition" },
    ws,
  );
  await expect(dialog.getByRole("alert")).toContainText("dashboard changed");
  await expect(dialog.getByRole("button", { name: "Save report" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Source", exact: true }).click();
  await expect(dialog.getByLabel("Report source")).toHaveValue("My unsaved work");
  expect((await read()).pages[1]?.widgets?.[0]?.options?.body).toBe("Current edition");
  const { code } = (await app.call("devices.pair_start", {
    name: "Display",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Display" }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + target);
  await expect(page.frameLocator("iframe").getByText("Current edition")).toBeVisible();
  await expect(page.getByRole("button", { name: /^(Add|Edit|Remove) report$/ })).toHaveCount(0);
});

test("pinning a chart skips a first report page and preserves the hidden source", async ({ app, page }) => {
  const { ws, d, read } = await make(app);
  const next = (await app.call(
    "dashboards.report_save",
    { id: d.id, version: d.version, title: "Read first", format: "markdown", body: copy },
    ws,
  )) as Dashboard;
  await app.call(
    "dashboards.save",
    { id: d.id, title: d.title, version: next.version, pages: [...next.pages].reverse() },
    ws,
  );
  const chat = (await app.call("conversations.create", { title: "Channel analysis" }, ws)) as { id: string };
  const prompt = "Graph enquiries from the workshop";
  app.ai.turns.push({
    when: prompt,
    steps: [() => ({ text: "~~~bar\ntitle: Enquiries\nDay,Count\nFriday,9\nSaturday,18\n~~~" })],
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(prompt);
  await box.press("Enter");
  await page.getByRole("button", { name: "Pin to dashboard" }).click();
  const dialog = page.getByRole("dialog", { name: "Pin to dashboard" });
  await dialog.getByRole("combobox", { name: "Destination" }).click();
  await page.getByRole("option", { name: "Campaign results" }).click();
  const picker = dialog.getByRole("combobox", { name: "Page" });
  await expect(picker).toHaveText("Overview");
  await picker.click();
  await expect(page.getByRole("option", { name: "Read first" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await dialog.getByRole("button", { name: "Pin and open" }).click();
  await expect(page.getByRole("heading", { name: "Campaign results" })).toBeVisible();
  const result = await read();
  expect(result.pages[0]).toEqual(next.pages[1]);
  expect(result.pages[1]?.widgets).toHaveLength(2);
  await page.getByRole("radio", { name: "Read first" }).click();
  await expect(page.frameLocator("iframe").getByRole("table")).toContainText("Parent referrals");
});

test("a live report rejects the wrong workspace and closes when a viewer loses workspace access", async ({
  app,
  browser,
  page,
}) => {
  const { ws, d, path } = await make(app);
  const other = await app.workspace("Separate project");
  const next = (await app.call(
    "dashboards.report_save",
    { id: d.id, version: d.version, title: "Weekly review", format: "markdown", body: copy },
    ws,
  )) as Dashboard;
  const tab = next.pages[1]!.id!;
  await app.open(page, path + "?page=" + tab, ws);
  const paired = await browser.newPage();
  try {
    const name = "Lobby monitor";
    const { code } = (await app.call("devices.pair_start", {
      name,
      role: "viewer",
      workspaces: [other, ws],
    })) as { code: string };
    const response = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name, code }),
    });
    const { ok } = (await response.json()) as { ok: { token: string } };
    await paired.addInitScript(
      ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
      [new URL(app.url).host, other] as const,
    );
    await paired.goto(app.url + "/#token=" + ok.token);
    await page.getByRole("button", { name: "Share live dashboard" }).click();
    const url = new URL(await page.getByRole("textbox", { name: "Live dashboard link" }).inputValue());
    expect(url.searchParams.get("page")).toBe(tab);
    const wrong = new URL(url);
    wrong.searchParams.set("workspace", other);
    await paired.goto(wrong.href);
    const refused = paired.getByText("This live dashboard is unavailable");
    await expect(refused).toBeVisible();
    await expect(paired.locator("iframe")).toHaveCount(0);
    await paired.goto(url.href);
    await expect(paired.frameLocator("iframe").getByRole("table")).toContainText("Parent referrals");
    await page.getByRole("button", { name: "Remove access for Lobby monitor" }).click();
    await page.getByRole("button", { name: "Remove workspace access" }).click();
    await expect(refused).toBeVisible({ timeout: 15000 });
    await expect(paired.locator("iframe")).toHaveCount(0);
    await paired.reload();
    await expect(refused).toBeVisible();
    await expect(paired.locator("iframe")).toHaveCount(0);
  } finally {
    await paired.close();
  }
});

test("a faster report rendering keeps an unchanged document and never shows a different revision early", async ({
  app,
  page,
}) => {
  const { d, ws, path } = await make(app);
  const body = Array.from(
    { length: 40 },
    (_, index) => "## Week " + (index + 1) + "\n\nWorkshop attendance and conversion.",
  ).join("\n\n");
  const args = { id: d.id, version: d.version, title: "Weekly report", format: "markdown", body };
  const saved = (await app.call("dashboards.report_save", args, ws)) as Dashboard;
  const report = saved.pages[1]!;
  const widget = report.widgets![0]!;
  let holdBoard = false;
  let holdRendering = false;
  const boards: (() => void)[] = [];
  const renderings: (() => void)[] = [];
  // Preserve the engine's real replies. Release the two reads in opposite orders.
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const calls = new Map<number, string>();
    socket.onMessage((raw) => {
      const req = JSON.parse(String(raw));
      if (req.input?.id === d.id && (req.op === "dashboards.get" || req.op === "dashboards.data"))
        calls.set(req.id, req.op);
      server.send(raw);
    });
    server.onMessage((raw) => {
      const message = JSON.parse(String(raw));
      const op = calls.get(message.id);
      calls.delete(message.id);
      const send = () => socket.send(raw);
      if (op === "dashboards.get" && holdBoard) boards.push(send);
      else if (op === "dashboards.data" && message.ok?.[widget.id!]?.html && holdRendering)
        renderings.push(send);
      else send();
    });
  });
  const release = (replies: (() => void)[]) => {
    for (const send of replies.splice(0)) send();
  };
  await app.open(page, path + "?page=" + report.id, ws);
  const viewer = page.getByRole("region", { name: "Report page" });
  const frame = viewer.locator("iframe");
  const doc = frame.contentFrame().locator("body");
  const refresh = page.getByRole("button", { name: "Refresh dashboard" });
  await expect(doc).toContainText("Week 40");
  await doc.evaluate((el) => {
    el.dataset.check = "still reading";
    const first = el.querySelector("h2")!;
    el.ownerDocument.getSelection()!.selectAllChildren(first);
    el.ownerDocument.scrollingElement!.scrollTop = 420;
  });
  async function stillReading() {
    await expect(doc).toHaveAttribute("data-check", "still reading");
    expect(
      await doc.evaluate((el) => [
        el.ownerDocument.scrollingElement!.scrollTop,
        el.ownerDocument.getSelection()?.toString(),
      ]),
    ).toEqual([420, "Week 1"]);
  }
  await stillReading();
  holdBoard = holdRendering = true;
  const renamed = (await app.call(
    "dashboards.save",
    { id: d.id, version: saved.version, title: "New campaign", pages: saved.pages },
    ws,
  )) as Dashboard;
  await expect.poll(() => boards.length).toBeGreaterThan(0);
  await expect.poll(() => renderings.length).toBeGreaterThan(0);
  await expect(refresh).toBeDisabled();
  release(renderings);
  await expect(refresh).toBeEnabled();
  await expect(viewer).toContainText("Version 2");
  await stillReading();
  holdBoard = false;
  release(boards);
  await expect(viewer).toContainText("Version 3");
  await expect.poll(() => renderings.length).toBeGreaterThan(0);
  await stillReading();
  holdRendering = false;
  release(renderings);
  await expect(refresh).toBeEnabled();
  await stillReading();

  // A new source must retire the previous document before its rendering arrives.
  holdRendering = true;
  const updated = (await app.call(
    "dashboards.report_save",
    { ...args, page: report.id, version: renamed.version, body: "## New edition" },
    ws,
  )) as Dashboard;
  await expect(viewer).toContainText("Version 4");
  await expect(frame).toHaveCount(0);
  await expect.poll(() => renderings.length).toBeGreaterThan(0);
  holdRendering = false;
  release(renderings);
  await expect(doc).toContainText("New edition");
  await expect(doc).not.toHaveAttribute("data-check", "still reading");
  await expect(doc).not.toContainText("Week 40");

  // If changed markup beats the board, do not display it under the previous version.
  holdBoard = holdRendering = true;
  await app.call(
    "dashboards.report_save",
    { ...args, page: report.id, version: updated.version, body: "## Revised totals" },
    ws,
  );
  await expect.poll(() => boards.length).toBeGreaterThan(0);
  await expect.poll(() => renderings.length).toBeGreaterThan(0);
  await expect(refresh).toBeDisabled();
  holdRendering = false;
  release(renderings);
  await expect(refresh).toBeEnabled();
  await expect(viewer).toContainText("Version 4");
  await expect(frame).toHaveCount(0);
  holdBoard = false;
  release(boards);
  await expect(viewer).toContainText("Version 5");
  await expect(doc).toContainText("Revised totals");
});
