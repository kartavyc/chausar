import type { Page } from "@playwright/test";
import type { Dashboard } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { viewer } from "./dashboard-viewer";
import { expect, test, type Stage } from "./fixtures";

const title = "Fern Street nursery";
const html = `<!doctype html><html lang="en"><head><title>Spring</title>
<style>main { display: grid; gap: 16px } h1 { color: #11664c }</style></head>
<body><main><h1>Spring inventory</h1>${Array.from({ length: 36 }, (_, i) => `<p>Tray ${i + 1}</p>`).join("")}</main></body></html>`;
const stock = { title: "Trays", format: "html", body: html };
const notes = { title: "Checklist", format: "markdown", body: "## Today\n\n- [x] Water the seedlings" };

async function nursery(app: Stage) {
  const ws = await app.workspace(title);
  const { id, version } = (await app.call(
    "dashboards.save",
    { title, pages: [{ title: "Overview", widgets: [] }] },
    ws,
  )) as Dashboard;
  const read = () => app.call("dashboards.get", { id }, ws) as Promise<Dashboard>;
  return { ws, id, version, read };
}

function report(page: Page) {
  return page.getByRole("region", { name: /^(Report page|रिपोर्ट पेज)$/ }).locator("iframe");
}

async function mark(page: Page) {
  const frame = report(page);
  await expect(frame).toHaveAttribute("sandbox", "");
  await expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
  const doc = frame.contentFrame();
  await expect(doc.locator("h1")).toHaveText("Spring inventory");
  await expect(doc.locator("main")).toHaveCSS("display", "grid");
  await expect(doc.locator("meta[http-equiv='Content-Security-Policy']")).toHaveAttribute(
    "content",
    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'",
  );
  const body = doc.locator("body");
  await body.evaluate((el) => {
    el.dataset.reading = "spring";
    el.ownerDocument.getSelection()!.selectAllChildren(el.querySelector("h1")!);
    el.ownerDocument.scrollingElement!.scrollTop = 320;
  });
  return async () => {
    await expect(body).toHaveAttribute("data-reading", "spring");
    expect(
      await body.evaluate((el) => [
        el.ownerDocument.getSelection()?.toString(),
        el.ownerDocument.scrollingElement!.scrollTop,
      ]),
    ).toEqual(["Spring inventory", 320]);
  };
}

test("the agent gets actionable failures, corrects both reports and the owner browses the saved tabs", async ({
  app,
  page,
}) => {
  const { ws, id, version, read } = await nursery(app);
  const prompt = "Add a stock report and a checklist to the nursery dashboard";
  const failures: unknown[] = [];
  const badStyle = html.replace("color: #11664c", "background: url(/api/report-trap)");
  const save = (input: Record<string, unknown>) => ({ tool: { name: "dashboards.report_save", input } });
  const savedBoard = (out: unknown) => {
    const match = /^<outside source="dashboards.report_save">([\s\S]*)<\/outside>$/.exec(String(out));
    return match ? (JSON.parse(match[1]!) as Dashboard) : undefined;
  };
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "dashboards.report_preview", input: { format: "html", body: badStyle } } }),
      ([issue]) => {
        failures.push(issue);
        if (!JSON.stringify(issue).includes("Check style rule 2")) return { text: "Missing style error." };
        return save({ id, version, ...stock });
      },
      ([, saved]) => {
        const board = savedBoard(saved);
        if (!board) return { text: "Could not save the stock report." };
        return save({
          id,
          version: board.version,
          ...notes,
          body: "## Today\n\n<iframe src='/api/report-trap'></iframe>",
        });
      },
      ([, saved, issue]) => {
        failures.push(issue);
        const board = savedBoard(saved);
        if (!board || !JSON.stringify(issue).includes("Use Markdown without embedded HTML"))
          return { text: "Could not correct the checklist." };
        return save({ id, version: board.version, ...notes });
      },
      (out) => ({
        text: savedBoard(out.at(-1))?.pages.length === 3 ? "Both reports saved." : "Save failed.",
      }),
    ],
  });
  const requests: string[] = [];
  await page.route("**/api/report-trap", async (route) => {
    requests.push(route.request().url());
    await route.abort();
  });
  await desktopComputers(page, app, ws, []);
  await page.goto("http://tauri.localhost/chat/new");
  const box = page.locator("textarea[data-message]").last();
  await box.fill(prompt);
  await box.press("Enter");
  await expect(page.getByRole("log")).toContainText("Both reports saved.", { timeout: 12000 });
  expect(failures).toMatchObject([
    {
      error: {
        code: "invalid_input",
        message: expect.stringContaining("Check style rule 2"),
        recovery: expect.stringContaining("Remove imports"),
      },
    },
    {
      error: {
        code: "invalid_input",
        message: expect.stringContaining("Use Markdown without embedded HTML"),
      },
    },
  ]);
  expect(JSON.stringify(failures)).not.toContain("report-trap");
  const board = await read();
  expect(board.version).toBe(version + 2);
  expect(board.pages.slice(1).map((p) => p.widgets?.[0]?.options)).toMatchObject([
    { author: expect.stringMatching(/^agent:/), format: stock.format, body: stock.body },
    { author: expect.stringMatching(/^agent:/), format: notes.format, body: notes.body },
  ]);
  await page.getByRole("link", { name: "Dashboards", exact: true }).click();
  await page
    .getByRole("region", { name: "Saved dashboards" })
    .getByRole("link", { name: new RegExp(title) })
    .click();
  const choose = (name: string) => page.getByRole("radio", { name }).click();
  await choose(stock.title);
  const reading = await mark(page);
  await choose(notes.title);
  await expect(report(page).contentFrame().getByText("☑ Water the seedlings")).toBeVisible();
  await choose("Overview");
  await expect(page.getByRole("region", { name: "Report page" })).toHaveCount(0);
  await expect(page.locator("section[hidden][inert] iframe")).toHaveCount(2);
  await expect(page.locator("iframe:visible")).toHaveCount(0);
  await choose(stock.title);
  await reading();

  // Reordering preserves the frame. Editing an inactive page removes that
  // document until the reader opens the page again.
  const reordered = (await app.call(
    "dashboards.save",
    {
      id,
      title,
      version: board.version,
      pages: board.pages.toReversed(),
    },
    ws,
  )) as Dashboard;
  await expect(page.getByRole("region", { name: "Report page" })).toContainText(
    "Version " + reordered.version,
  );
  await reading();
  await app.call(
    "dashboards.report_save",
    {
      id,
      version: reordered.version,
      page: board.pages[2]!.id,
      ...notes,
      body: "## Tomorrow",
    },
    ws,
  );
  await expect(page.locator("iframe")).toHaveCount(1);
  await reading();
  await choose(notes.title);
  await expect(report(page).contentFrame().getByRole("heading")).toHaveText("Tomorrow");
  expect(requests).toEqual([]);
});

test("owner edits keep an unchanged report in Hindi and on a paired live display", async ({
  app,
  page,
  browser,
}) => {
  const { ws, id, version, read } = await nursery(app);
  await app.call("dashboards.report_save", { id, version, ...stock }, ws);
  const board = (await app.call(
    "dashboards.report_save",
    { id, version: version + 1, ...notes },
    ws,
  )) as Dashboard;
  const tab = board.pages[1]!.id!;
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/dashboards/" + id + "?page=" + tab, ws);
  const live = await browser.newPage();
  try {
    await viewer(app, live, [ws], "Greenhouse");
    await page.getByRole("button", { name: "लाइव डैशबोर्ड साझा करें" }).click();
    await live.goto(await page.getByRole("dialog").getByRole("textbox").inputValue());
    await page.keyboard.press("Escape");
    const ownerReading = await mark(page);
    const liveReading = await mark(live);
    await live.getByRole("button", { name: "Next page" }).click();
    await expect(report(live).contentFrame().getByText("☑ Water the seedlings")).toBeVisible();
    await live.getByRole("button", { name: "Next page" }).click();
    await expect(live.getByText("Overview · 1/3")).toBeVisible();
    await live.getByRole("button", { name: "Next page" }).click();
    await liveReading();

    const edit = page.getByRole("button", { name: "रिपोर्ट बदलें" });
    const dialog = page.getByRole("dialog");
    const source = dialog.getByLabel("रिपोर्ट का मूल पाठ");
    const preview = dialog.getByRole("button", { name: "रिपोर्ट का पूर्वावलोकन देखें" });
    const save = dialog.getByRole("button", { name: "रिपोर्ट सहेजें" });
    await edit.click();
    const invalid = html.replace("</main>", "<script>print()</script></main>");
    await source.fill(invalid);
    await preview.click();
    await expect(dialog.getByText(/रिपोर्ट से स्क्रिप्ट हटाएँ/)).toBeVisible();
    await expect(dialog.locator("iframe")).toHaveCount(0);
    await expect(source).toHaveValue(invalid);
    expect(await read()).toEqual(board);
    // A different saved source can produce exactly the same rendered page.
    const renamed = html.replace("<title>Spring</title>", "<title>Spring trays</title>");
    await source.fill(renamed);
    await dialog.getByLabel("रिपोर्ट का शीर्षक").fill("Spring trays");
    await preview.click();
    await expect(dialog.locator("iframe")).toHaveAttribute("sandbox", "");
    await save.click();
    for (const screen of [page, live]) await expect(report(screen)).toHaveAttribute("title", "Spring trays");
    expect((await read()).pages[1]?.widgets?.[0]?.options?.body).toBe(renamed);
    await ownerReading();
    await liveReading();

    await edit.click();
    await source.fill(html.replace("Spring inventory", "Summer inventory"));
    await preview.click();
    await save.click();
    for (const screen of [page, live]) {
      const doc = report(screen).contentFrame();
      await expect(doc.locator("h1")).toHaveText("Summer inventory");
      await expect(doc.locator("body")).not.toHaveAttribute("data-reading", "spring");
    }
    expect((await read()).pages[1]?.id).toBe(tab);
    await expect(live.locator("iframe")).toHaveCount(2);
    await page.getByRole("button", { name: "लाइव डैशबोर्ड साझा करें" }).click();
    await page.getByRole("button", { name: "Greenhouse की पहुँच हटाएँ" }).click();
    await page.getByRole("button", { name: "डिवाइस हटाएँ", exact: true }).click();
    await expect(live.locator("iframe")).toHaveCount(0, { timeout: 15000 });
  } finally {
    await live.close();
  }
});
