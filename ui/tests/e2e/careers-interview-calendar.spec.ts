import { waiting } from "./careers-story";
import { join } from "node:path";
import { createServer } from "node:http";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

function seed(db: DatabaseSync, ws: string) {
  const account = "con_calendar_" + ws;
  const now = Date.now();

  // A saved list in this temporary home. No token and no live account.
  db.exec("PRAGMA busy_timeout=5000");
  db.prepare(
    `INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at)
   VALUES(?,?,'gcal','Desk','api_key','ready',?,'[]','{"base_url":"http://127.0.0.1:1"}',?,?)`,
  ).run(
    account,
    ws,
    JSON.stringify({ id: "practice", name: "Practice", email: "calendar@example.test" }),
    now,
    now,
  );
  for (const [name, writable] of [
    ["Team", 1],
    ["Birthdays", 0],
  ] as const) {
    db.prepare(
      `INSERT INTO cal_calendars(id,workspace_id,connection_id,external_id,name,timezone,is_primary,writable,created_at,updated_at)
    VALUES(?,?,?,?,?,'UTC',0,?,?,?)`,
    ).run("cal_" + ws + name, ws, account, name, name, writable, now, now);
  }
  return account;
}
test("an owner can choose a writable interview calendar, see a lost connection and return to local", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Interview scheduling");
  const elsewhere = await app.workspace("Separate business");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    const account = seed(db, ws);
    const attempted: string[] = [];
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((msg) => {
        const f = JSON.parse(String(msg));
        if (
          [
            "calendar.book",
            "calendar.refresh_list",
            "calendar.sync",
            "calendar.cancel",
            "connections.test",
          ].includes(f.op)
        )
          attempted.push(f.op);
        host.send(msg);
      });
      host.onMessage((msg) => socket.send(msg));
    });
    await app.open(page, "/careers", ws);
    const detail = page.locator("details").filter({ hasText: "Messages and calendar" });
    const open = async () => {
      if (!(await detail.evaluate((e) => e.hasAttribute("open")))) await detail.locator("summary").click();
    };
    await open();
    await expect(detail.getByText("Interview calendar · Chausar")).toBeVisible();
    const choose = detail.getByRole("combobox", { name: "Calendar for new confirmations" });
    await choose.click();
    await expect(page.getByRole("option", { name: /Birthdays/ })).toHaveCount(0);
    await page.getByRole("option", { name: /Team.*calendar@example.test/ }).click();
    await expect(detail.getByText(/No guests are invited/)).toBeVisible();
    const setting = async (id: string) =>
      (await app.call("careers.interview_calendar", {}, id)) as { selected?: { name: string } | null };
    expect((await setting(ws)).selected).toBeFalsy();
    await detail.getByRole("button", { name: "Use this calendar" }).click();
    const heading = detail.getByText(/Interview calendar · Team/);
    await expect(heading).toBeVisible();
    await page.reload();
    await open();
    await expect(heading).toBeVisible();
    expect((await setting(elsewhere)).selected).toBeFalsy();
    expect((await setting(ws)).selected?.name).toBe("Team");
    await page.setViewportSize({ width: 390, height: 844 });
    await detail.scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath("calendar.png") });
    db.prepare("UPDATE connections SET orphaned=1 WHERE id=?").run(account);
    await page.reload();
    await open();
    await expect(detail.getByText(/saved calendar is unavailable/)).toBeVisible();
    expect((await setting(ws)).selected?.name).toBe("Team");
    await choose.click();
    await page.getByRole("option", { name: "Chausar", exact: true }).click();
    await detail.getByRole("button", { name: "Use this calendar" }).click();
    await expect(detail.getByText("Interview calendar · Chausar")).toBeVisible();
    expect((await setting(ws)).selected).toBeFalsy();
    expect(attempted).toEqual([]);
  } finally {
    db.close();
  }
});

test("a failed calendar write is actionable from Today and retries only on the original account", async ({
  browser,
  app,
  page,
}, info) => {
  const ws = await app.workspace("Interview recovery");
  const { person, role } = await waiting(app.call, ws);
  const call = async (op: string, input: unknown = {}) => app.call(op, input, ws);
  const statement = async (text: string) =>
    ((await call("careers.statement_add", { candidate_id: person, kind: "call", text })) as { id: string })
      .id;
  const start = Math.floor(Date.now() / 60_000) * 60_000 + 3 * 86_400_000;
  const slot = { starts_at: start, ends_at: start + 30 * 60_000 };
  const quote = "I can do that time";
  await call("careers.availability_set", {
    candidate_id: person,
    slots: [slot],
    statement_id: await statement(quote),
    quote,
  });
  const {
    interview: { id },
  } = (await call("careers.interview_propose", { opportunity_id: role, slots: [slot] })) as {
    interview: { id: string };
  };
  await call("careers.interview_schedule", {
    id,
    ...slot,
    reference: { source: "email", id: "message-1", dated: Date.now() - 1000 },
  });
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  let mode = "moved";
  const requests: string[] = [];
  const local = createServer((req, res) => {
    res.setHeader("content-type", "application/json");
    if (req.method === "GET" && req.url === "/v1/models") return res.end('{"data":[]}');
    requests.push(req.method + " " + req.url);
    if (req.method !== "GET" || req.url !== "/calendars/Team/events/outside" || mode === "missing") {
      res.statusCode = 404;
      return res.end("{}");
    }
    const startAt = mode === "moved" ? start + 3600000 : start;
    res.end(
      JSON.stringify(
        mode === "cancelled"
          ? { id: "outside", status: "cancelled" }
          : {
              id: "outside",
              status: "confirmed",
              summary: "Interview",
              start: { dateTime: new Date(startAt).toISOString() },
              end: { dateTime: new Date(startAt + 30 * 60000).toISOString() },
              attendees: mode === "guests" ? [{ email: "added@example.test" }] : [],
            },
      ),
    );
  });
  const port = await new Promise<number>((resolve) =>
    local.listen(0, "127.0.0.1", () => {
      const address = local.address();
      if (address && typeof address !== "string") resolve(address.port);
    }),
  );
  try {
    // Put a fictional bearer in the disposable vault via a key-based connector.
    // Both that connector and the calendar use this same loopback server.
    const { connection_id: account } = (await call("connections.start", {
      connector: "openai",
      config: { base_url: "http://127.0.0.1:" + port },
      values: { token: "loopback-only" },
    })) as { connection_id: string };
    const sample = seed(db, ws);
    db.prepare(
      "UPDATE connections SET connector='gcal', account=(SELECT account FROM connections WHERE id=?),label='Desk' WHERE id=?",
    ).run(sample, account);
    db.prepare("UPDATE cal_calendars SET connection_id=? WHERE connection_id=?").run(account, sample);
    const list = (await call("careers.interview_calendar")) as { calendars: { fingerprint: string }[] };
    await call("careers.interview_calendar_save", { choice: list.calendars[0]!.fingerprint });
    db.prepare("UPDATE connections SET orphaned=1 WHERE id=?").run(account);
    const yes = "Yes, Thursday at 10 works for me";
    await call("careers.interview_confirm", { id, statement_id: await statement(yes), quote: yes });
    await app.open(page, "/careers", ws);
    await page.getByText("Check the calendar for Aarav Kulkarni").click();
    const panel = page.getByRole("complementary");
    await expect(panel.getByText("Interview calendar · Team")).toBeVisible();
    await expect(panel.getByText(/nothing is sent/)).toBeVisible();
    await page.screenshot({ path: info.outputPath("calendar-recovery.png") });
    await call("careers.interview_calendar_save", { choice: "local" });
    db.prepare("UPDATE connections SET orphaned=0 WHERE id=?").run(account);
    await panel.getByRole("button", { name: "Retry calendar update" }).click();
    await expect(panel.getByRole("link", { name: "Check approvals" })).toBeVisible();
    await expect
      .poll(async () =>
        ((await call("approvals.list", {})) as { tool: string; state: string }[]).some(
          (a) => a.tool === "calendar.book" && a.state === "pending",
        ),
      )
      .toBe(true);
    await expect(panel.getByText("Interview calendar · Team")).toBeVisible();

    // Simulate the linked event from an earlier sync. The actual interview
    // remains unchanged even if the source moves it or removes it.
    db.prepare(
      `INSERT INTO cal_events(id,workspace_id,calendar_id,external_id,title,start_at,end_at,all_day,timezone,attendees,busy,state,origin,created_at,updated_at)
      VALUES('linked',?,?,'outside','Interview',?,?,0,'UTC','[]',1,'scheduled',?,?,?)`,
    ).run(ws, "cal_" + ws + "Team", start, slot.ends_at, "key:managed:careers:" + id, start, start);
    db.prepare("UPDATE careers_interviews SET calendar_event='linked',calendar_error=NULL WHERE id=?").run(
      id,
    );
    await app.open(page, `/careers?panel=job-interview:${person}~${id}`, ws);
    const check = panel.getByRole("button", { name: /Check booking|Check again/ });
    await expect(check).toBeVisible();
    expect(requests).toEqual([]);
    const numbers = () => call("careers.numbers");
    const interview = async () =>
      (
        (await call("careers.interviews", { candidate_id: person })) as {
          confirmed_at: number;
          state: string;
        }[]
      )[0];
    const original = await interview();
    const saved = (await call("careers.report", { candidate_id: person, in_week_of: start })) as {
      text: string;
    };
    expect(await numbers()).toMatchObject({ interviews: 1, interviews_to_check: 0 });
    await check.click();
    await expect(panel.getByText(/Calendar time ·.*\(IST|Calendar time ·.*\(GMT/)).toBeVisible();
    await expect(panel.getByText(/Original time ·.*\(IST|Original time ·.*\(GMT/)).toBeVisible();
    await expect(panel.getByRole("button", { name: "Check again" })).toBeVisible();
    await expect(page.getByText("1 with a booking to check")).toBeVisible();
    await expect(page.getByText("1 waiting for an employer")).toHaveCount(0);
    await expect(panel.getByText("Not counted until checked")).toBeVisible();
    await expect(panel.getByText(/promised|Prepare them/)).toHaveCount(0);
    await expect(page.getByText("Check the interview for Aarav Kulkarni")).toBeVisible();
    await expect(page.getByText("Check the calendar for Aarav Kulkarni")).toHaveCount(0);
    await expect(page.getByText(/Prepare the candidate for Orbit/)).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("interview-moved.png") });
    mode = "missing";
    await check.click();
    await expect(panel.getByText(/Event unavailable/)).toBeVisible();
    await expect(panel.getByText(/Cancelled/)).toHaveCount(0);
    mode = "cancelled";
    await check.click();
    await expect(panel.getByText("Cancelled on the original calendar")).toBeVisible();
    await page.reload();
    await expect(panel.getByText("Not counted until checked")).toBeVisible();
    await expect(panel.getByText("Cancelled on the original calendar")).toBeVisible();
    await expect(panel.getByText(/They confirmed on/)).toBeVisible();
    await expect(panel.getByText(/message-1/)).toBeVisible();
    await page.screenshot({ path: info.outputPath("interview-mismatch.png") });
    expect(await interview()).toMatchObject({
      ...original,
      counts: false,
      calendar_review: "cancelled",
      state: "confirmed",
    });
    expect(await numbers()).toMatchObject({ interviews: 0, interviews_to_check: 1 });
    await page.goto(app.url + "/careers/numbers?panel=job-report:" + person);
    await expect(panel.getByText("An interview in this saved report has changed.")).toBeVisible();
    expect(await call("careers.reports", { candidate_id: person })).toMatchObject([
      { text: saved.text, changed_interviews: [id] },
    ]);
    await panel.getByRole("button", { name: "Check interview" }).click();
    await expect(panel.getByText("Not counted until checked")).toBeVisible();
    await page.goto(app.url + "/careers/numbers");
    await expect(page.getByText("Interviews to check")).toBeVisible();
    await page.getByText("Interviews to check").click();
    await page.getByText("Check the interview for Aarav Kulkarni").click();
    await expect(panel.getByText("Not counted until checked")).toBeVisible();

    const pairing = (await app.call("devices.pair_start", {
      name: "Guest",
      role: "viewer",
      workspaces: [ws],
    })) as { code: string };
    const paired = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pairing.code, name: "Guest" }),
    });
    const { ok } = (await paired.json()) as { ok: { token: string } };
    const viewer = await browser.newPage();
    try {
      await viewer.goto(app.url + "/#token=" + ok.token);
      await expect(viewer.locator("main").first()).toBeVisible();
      await viewer.goto(app.url + `/careers?panel=job-interview:${person}~${id}`);
      const readOnly = viewer.getByRole("complementary");
      await expect(readOnly.getByText(/Ask the owner to check/)).toBeVisible();
      await expect(
        readOnly.getByRole("button", { name: /Check booking|Check again|Change the time|It was called off/ }),
      ).toHaveCount(0);
      await viewer.screenshot({ path: info.outputPath("interview-viewer.png") });
    } finally {
      await viewer.close();
    }
    await page.setViewportSize({ width: 390, height: 844 });
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi", scheme: "dark" }));
    });
    await page.reload();
    const phone = page.getByRole("dialog", { name: "विवरण" });
    await expect(phone.getByText("जाँच होने तक गिनती से बाहर")).toBeVisible();
    await expect(phone.getByText("मूल कैलेंडर में रद्द हो गया है")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("interview-phone-hi.png") });
    mode = "guests";
    const again = phone.getByRole("button", { name: "फिर जाँचें" });
    await again.click();
    await expect(phone.getByText("मेहमानों की सूची बदली है।")).toBeVisible();
    await expect(phone.getByText("पहले कैलेंडर में कार्यक्रम रद्द दिखा था।")).toBeVisible();
    expect(await numbers()).toMatchObject({ interviews: 0, interviews_to_check: 1 });
    mode = "matches";
    await again.click();
    await expect(phone.getByText("कुल इंटरव्यू में गिना गया है।")).toBeVisible();
    await expect(phone.getByText("जाँच होने तक गिनती से बाहर")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("interview-restored-hi.png") });
    expect(await numbers()).toMatchObject({ interviews: 1, interviews_to_check: 0 });
    expect(await interview()).toEqual(original);
    expect(await call("careers.reports", { candidate_id: person })).toMatchObject([
      { text: saved.text, changed_interviews: [] },
    ]);
    expect(requests).toEqual(Array(5).fill("GET /calendars/Team/events/outside"));
    expect(((await call("careers.terms")) as { is_set: boolean }[]).every((x) => !x.is_set)).toBe(true);
  } finally {
    db.close();
    local.closeAllConnections();
    local.close();
  }
});
