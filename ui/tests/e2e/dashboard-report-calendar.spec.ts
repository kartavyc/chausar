import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Dashboard, Summary } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";

async function press(app: Stage, page: Page) {
  const ws = await app.workspace("River press");
  const other = await app.workspace("Other print shop");
  const { to: day } = (await app.call("money.summary", {}, ws)) as Summary;
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Order book",
      pages: [{ title: "Workshop", widgets: [] }],
    },
    ws,
  )) as Dashboard;
  const read = () => app.call("dashboards.get", { id: board.id }, ws) as Promise<Dashboard>;
  // Saved calendar copies only. No booking, invitations, sync or provider calls.
  function entry(id: string, title: string, hour: number, workspace = ws, days?: number) {
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      db.exec("PRAGMA busy_timeout=5000");
      const cal = "cal-private-" + workspace;
      const at = Date.parse(day + (days ? "T00:00:00Z" : "T00:00:00+05:30")) + hour * 3600000;
      const until = at + (days ? days * 86400000 : 3600000);
      db.prepare(
        `INSERT OR IGNORE INTO cal_calendars(id,workspace_id,name,timezone,is_primary,writable,created_at,updated_at)
        VALUES(?,?,'Internal calendar','UTC',1,1,?,?)`,
      ).run(cal, workspace, at, at);
      db.prepare(
        `INSERT INTO cal_events(id,workspace_id,calendar_id,external_id,title,description,location,start_at,end_at,all_day,timezone,attendees,busy,state,origin,created_at,updated_at)
        VALUES(?,?,?, ?,?,'Private rate https://example.test/room','Back office',?,?,?,'UTC','["private-guest@example.test"]',1,'scheduled','sync',?,?)
        ON CONFLICT(id) DO UPDATE SET title=excluded.title,start_at=excluded.start_at,end_at=excluded.end_at,all_day=excluded.all_day`,
      ).run(id, workspace, cal, "external-" + id, title, at, until, days ? 1 : 0, at, at);
    } finally {
      db.close();
    }
  }
  entry("event-hidden", "Other workspace", 10, other);
  entry("event-paper", "Private paper supplier [untrusted](link)", 10);
  entry("event-tint", "Ink check", 10.5);
  entry("event-next", "Tomorrow’s samples", 34);
  entry("event-past", "Yesterday’s pickup", -14);
  const calls: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const { op } = JSON.parse(String(payload));
      if (op) calls.push(op);
    }),
  );
  app.ai.asked = [];
  await desktopComputers(page, app, ws, []);
  await page.goto("http://tauri.localhost/dashboards/" + board.id);
  await page.getByRole("button", { name: "Add report" }).click();
  const editor = page.getByRole("dialog", { name: "Add report" });
  const panel = editor.getByRole("region", { name: "Calendar times" });
  const open = editor.getByRole("button", { name: "Check calendar times" });
  const preview = editor.getByRole("button", { name: "Preview report" });
  const save = editor.getByRole("button", { name: "Save report" });
  const source = editor.getByLabel("Report source");
  return { editor, panel, open, preview, save, source, board, read, calls, day, ws, other, entry };
}

const hidden =
  /event-paper|external-|example.test|Private|Back office|Internal calendar|Ink check|untrusted|cal-private|Other workspace|[a-f0-9]{64}/;

test("a printer reviews a moved supplier visit, freezes a plan and deliberately updates one line in Hindi", async ({
  app,
  page,
}) => {
  const { editor, panel, open, preview, save, source, board, read, calls, day, ws, entry } = await press(
    app,
    page,
  );
  await editor.getByRole("button", { name: "Plan my day" }).click();
  await editor.getByText("Fill in the sections").click();
  await editor.getByLabel("Top priorities and time to set aside").fill("Keep the press free for proofs.");
  expect(calls).not.toContain("dashboards.report_calendar");
  await open.click();
  await expect(panel).toContainText("Private paper supplier");
  await expect(panel).toContainText("Overlaps another time");
  await expect(panel).not.toContainText(
    /Other workspace|Tomorrow|Yesterday|example.test|Back office|Private rate/,
  );
  await expect(panel.getByLabel("First day")).toHaveValue(day);
  await expect(panel.getByLabel("Last day")).toHaveValue(day);
  await panel.getByRole("button", { name: "Include time" }).first().click();
  await panel.getByLabel("Note for readers").fill("Collect [samples](order) <tag>.");
  const original = await source.inputValue();
  expect(original).toContain("- Calendar · " + day + " 10:00 – 11:00 · Asia/Kolkata (UTC+05:30)");
  expect(original).not.toMatch(hidden);
  await preview.click();
  const frame = editor.frameLocator("iframe").locator("body");
  await expect(frame).toContainText("Collect [samples](order) <tag>.");
  await expect(frame.locator("a,tag")).toHaveCount(0);
  entry("event-paper", "Private new time", 13);
  await save.click();
  await expect(panel).toContainText("This event changed");
  await expect(preview).toBeDisabled();
  await expect(source).toHaveValue(original);
  expect((await read()).version).toBe(board.version);
  await panel.getByRole("button", { name: "Use updated event" }).click();
  await expect(source).toHaveValue(/13:00 – 14:00.*Collect/);
  await preview.click();
  await expect(frame).toContainText("Keep the press free for proofs.");
  await save.click();
  const report = page.getByRole("region", { name: "Report page" }).frameLocator("iframe").locator("body");
  await expect(report).toContainText("13:00 – 14:00");
  const frozen = await read();
  expect(frozen.version).toBe(board.version + 1);
  expect(JSON.stringify(frozen)).not.toMatch(hidden);
  entry("event-paper", "Private final time", 15);
  const reads = calls.filter((op) => op === "dashboards.report_calendar").length;
  await page.evaluate(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  const viewer = page.getByRole("region", { name: "रिपोर्ट पेज" });
  await expect(viewer.frameLocator("iframe").locator("body")).toContainText("13:00 – 14:00");
  await viewer.getByRole("button", { name: "पाठ के रूप में पढ़ें" }).click();
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "रिपोर्ट का पाठ डाउनलोड करें" }).click();
  const text = await readFile(await (await download).path(), "utf8");
  expect(text).toContain("13:00 – 14:00");
  expect(text).not.toMatch(/15:00|Private|event-paper|example.test/);
  await page.keyboard.press("Escape");
  expect(calls.filter((op) => op === "dashboards.report_calendar")).toHaveLength(reads);
  await page.getByRole("button", { name: "रिपोर्ट बदलें" }).click();
  const edit = page.getByRole("dialog", { name: "रिपोर्ट बदलें" });
  await edit.getByRole("button", { name: "कैलेंडर में समय जाँचें" }).click();
  const times = edit.getByRole("region", { name: "कैलेंडर के समय" });
  await times.getByRole("searchbox").fill("final");
  await times.getByRole("button", { name: "समय जोड़ें" }).click();
  await times.getByRole("combobox").click();
  await page.getByRole("option", { name: /13:00/ }).click();
  await times.getByLabel(/पढ़ने वालों के लिए नोट/).fill("कागज़ के नमूने लें।");
  expect(await edit.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await edit.getByRole("button", { name: "रिपोर्ट का पूर्वावलोकन देखें" }).click();
  await edit.getByRole("button", { name: "रिपोर्ट सहेजें" }).click();
  await expect(viewer.frameLocator("iframe").locator("body")).toContainText("कागज़ के नमूने लें।");
  const revised = await read();
  expect(revised.version).toBe(frozen.version + 1);
  const html = (
    (await app.call("dashboards.export", { id: board.id, language: "hi" }, ws)) as { html: string }
  ).html;
  expect(html).toContain("कैलेंडर · " + day + " 15:00");
  expect(html).toContain("Keep the press free for proofs.");
  expect(html).not.toMatch(/13:00|Collect/);
  expect(html).not.toMatch(hidden);
  expect(
    calls.filter((op) =>
      /^(calendar\.|agents.ask|briefings.today|messages.send|dashboards.publish$)/.test(op),
    ),
  ).toEqual([]);
  expect(app.ai.asked).toEqual([]);
});

test("the meeting and weekly windows keep separate choices when a visit disappears", async ({
  page,
  app,
}) => {
  const { editor, panel, open, preview, source, day, read, board } = await press(app, page);
  await editor.getByRole("button", { name: "Meeting briefing" }).click();
  await open.click();
  await expect(panel).toContainText("Tomorrow’s samples");
  await expect(panel).not.toContainText("Yesterday");
  await panel
    .getByLabel("Last day")
    .fill(new Date(Date.parse(day) + 7 * 86400000).toISOString().slice(0, 10));
  await expect(panel).toContainText("Choose one to seven days");
  await expect(panel.getByRole("button", { name: "Include time" })).toHaveCount(0);
  await editor.getByRole("button", { name: "Status update" }).click();
  await open.click();
  await expect(panel).toContainText("Yesterday’s pickup");
  await expect(panel).not.toContainText("Tomorrow");
  await panel.getByRole("button", { name: "Include time" }).first().click();
  await panel.getByLabel("Note for readers").fill("Check delivery receipt.");
  await panel.getByRole("button", { name: "Include time" }).first().click();
  const before = await source.inputValue();
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000; DELETE FROM cal_events WHERE id='event-paper'");
  } finally {
    db.close();
  }
  await preview.click();
  await expect(panel).toContainText("no longer listed");
  await expect(preview).toBeDisabled();
  await expect(source).toHaveValue(before);
  await panel.getByRole("button", { name: "Remove from report" }).last().click();
  await expect(source).toHaveValue(/Check delivery receipt/);
  await expect(source).not.toHaveValue(new RegExp(day + " 10:00"));
  await preview.click();
  await expect(editor.frameLocator("iframe").locator("body")).toContainText("Check delivery receipt.");
  expect((await read()).version).toBe(board.version);
  expect(app.ai.asked).toEqual([]);
});

test("a reviewed paper quote keeps its finding across a changed source and a lost second source", async ({
  page,
  app,
}) => {
  const { editor, preview, save, source, read, board, calls, ws } = await press(app, page);
  const quote = (title: string) =>
    app.call(
      "objects.create",
      {
        type: "evidence",
        fields: { title, kind: "document", captured_at: Date.now() },
      },
      ws,
    ) as Promise<{ id: string }>;
  const paper = await quote("Paper cost sheet");
  const sample = await quote("Sample sizes");
  await editor.getByRole("button", { name: "Deep research" }).click();
  await editor.getByRole("button", { name: /Paper cost/ }).click();
  await editor.getByRole("button", { name: /Sample sizes/ }).click();
  await editor.getByRole("searchbox").fill("Unrelated");
  await editor.getByText("Fill in the sections").click();
  await editor.getByLabel(/Finding from .*Paper cost/).fill("Page 2 · ₹12 per sheet");
  await editor.getByLabel("What is still missing").fill("Check freight.");
  const before = await source.inputValue();
  await preview.click();
  await expect(editor.frameLocator("iframe").locator("body")).toContainText("₹12 per sheet");
  await app.call("objects.update", { id: paper.id, fields: { title: "Revised paper quote" } }, ws);
  await save.click();
  await expect(editor).toContainText("This saved source changed");
  expect(calls.filter((op) => op === "dashboards.report_save")).toHaveLength(1);
  await expect(source).toHaveValue(before);
  expect((await read()).version).toBe(board.version);
  await editor.getByRole("button", { name: "Use updated source" }).click();
  await expect(source).toHaveValue(/₹12 per sheet.*Revised paper quote/);
  await app.call("objects.archive", { id: sample.id }, ws);
  await preview.click();
  await expect(editor).toContainText("This source is unavailable");
  await editor.getByRole("button", { name: "Remove from report" }).click();
  await expect(source).not.toHaveValue(/Sample sizes/);
  await preview.click();
  await save.click();
  const report = page.getByRole("region", { name: "Report page" }).frameLocator("iframe").locator("body");
  await expect(report).toContainText("Check freight.");
  await expect(report).toContainText("Revised paper quote");
  const stored = JSON.stringify(await read());
  expect(stored).not.toContain(paper.id);
  expect(stored).not.toContain(sample.id);
  expect(calls).not.toContain("dashboards.report_calendar");
  expect(app.ai.asked).toEqual([]);
});

test("an unavailable calendar hides private titles and leaves the selected draft intact", async ({
  page,
  app,
}) => {
  let denied = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const { id, op } = JSON.parse(String(raw));
      if (denied && op === "dashboards.report_calendar")
        return socket.send(
          JSON.stringify({
            id,
            error: { code: "forbidden", message: "Calendar unavailable for this device." },
          }),
        );
      server.send(raw);
    });
    server.onMessage((raw) => socket.send(raw));
  });
  const { entry, editor, open, panel, source, preview } = await press(app, page);
  entry("event-copy", "Other delivery", 10);
  for (let i = 1; i <= 4; i++) entry("event-" + i, "Afternoon batch " + i, 13 + i);
  await editor.getByRole("button", { name: "Meeting briefing" }).click();
  await open.click();
  const include = panel.getByRole("button", { name: "Include time" });
  await include.first().click();
  await include.first().click();
  await expect(panel).toContainText("This line appears twice");
  await expect(preview).toBeDisabled();
  await panel.getByLabel("Note for readers").first().fill("Check both orders.");
  await expect(preview).toBeEnabled();
  for (let n = 0; n < 3; n++) await include.first().click();
  await expect(panel).toContainText("Five events included");
  await expect(include).toHaveCount(0);
  const prior = await source.inputValue();
  denied = true;
  const refresh = panel.getByRole("button", { name: "Refresh calendar times" });
  await refresh.click();
  await expect(panel).toContainText("Calendar unavailable for this device.");
  await expect(panel).not.toContainText(/Other delivery|Private paper supplier|Ink check|Afternoon batch/);
  await expect(source).toHaveValue(prior);
  await expect(preview).toBeDisabled();
  denied = false;
  await refresh.click();
  await expect(panel).toContainText("Other delivery");
  await expect(preview).toBeEnabled();
  await preview.click();
  const frame = editor.frameLocator("iframe").locator("body");
  await expect(frame).toContainText("Check both orders.");
  await expect(frame).not.toContainText(/Other delivery|Private paper supplier|Ink check|Afternoon batch/);
});

test("review full all-day dates, resolve a moved closure and keep private details out of the copy", async ({
  app,
  page,
}) => {
  const { editor, panel, open, preview, save, source, read, calls, day, ws, other, entry } = await press(
    app,
    page,
  );
  const shift = (days: number) => new Date(Date.parse(day) + days * 86400000).toISOString().slice(0, 10);
  entry("closed", "Private warehouse closure", -24, ws, 3);
  entry("foreign", "Other workspace closure", 0, other, 1);
  entry("past", "Ended yesterday", -24, ws, 1);
  entry("future", "Future all day", 24, ws, 1);
  await editor.getByRole("button", { name: "Plan my day" }).click();
  await open.click();
  await expect(panel).toContainText("Private warehouse closure");
  await expect(panel).not.toContainText(/Other workspace|Ended yesterday|Future all day/);
  await panel.getByRole("searchbox").fill("All day");
  await panel.getByRole("button", { name: "Include dates" }).click();
  await panel.getByLabel("Note for readers").fill("No deliveries.");
  const before = await source.inputValue();
  expect(before).toContain("- Calendar · " + shift(-1) + " – " + shift(1) + " · All day · No deliveries.");
  expect(before).not.toMatch(hidden);
  await preview.click();
  entry("closed", "Private revised closure", 0, ws, 1);
  await save.click();
  await expect(panel).toContainText("This event changed");
  await expect(source).toHaveValue(before);
  await expect(preview).toBeDisabled();
  await panel.getByRole("button", { name: "Use updated event" }).click();
  await preview.click();
  await save.click();
  const body = page.getByRole("region", { name: "Report page" }).frameLocator("iframe").locator("body");
  await expect(body).toContainText("Calendar · " + day + " · All day · No deliveries.");
  await expect(body).not.toContainText(/00:00|UTC|Private|example.test/);
  expect(JSON.stringify(await read())).not.toMatch(hidden);
  await page.evaluate(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  await page.getByRole("button", { name: "रिपोर्ट बदलें" }).click();
  const edit = page.getByRole("dialog", { name: "रिपोर्ट बदलें" });
  await edit.getByRole("button", { name: "कैलेंडर में समय जाँचें" }).click();
  const times = edit.getByRole("region", { name: "कैलेंडर के समय" });
  await times.getByRole("button", { name: "तारीखें जोड़ें" }).click();
  await times.getByLabel(/पढ़ने वालों के लिए नोट/).fill("No deliveries.");
  await expect(times).toContainText("यह पंक्ति दो बार है");
  await times.getByRole("combobox").click();
  await page.getByRole("option", { name: /All day/ }).click();
  await edit.getByRole("button", { name: "रिपोर्ट का पूर्वावलोकन देखें" }).click();
  const hindi = edit.frameLocator("iframe").locator("body");
  await expect(hindi).toContainText("कैलेंडर · " + day + " · पूरा दिन · No deliveries.");
  await expect(hindi).not.toContainText(/All day|Private|00:00/);
  expect(calls.filter((op) => /^(calendar\.|agents\.ask)/.test(op))).toEqual([]);
  expect(app.ai.asked).toEqual([]);
});
