import { waiting } from "./careers-story";
import { join } from "node:path";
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
  try {
    const account = seed(db, ws);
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
    ).run(
      ws,
      "cal_" + ws + "Team",
      start + 3600000,
      slot.ends_at + 3600000,
      "key:managed:careers:" + id,
      start,
      start,
    );
    db.prepare("UPDATE careers_interviews SET calendar_event='linked',calendar_error=NULL WHERE id=?").run(
      id,
    );
    await app.open(page, `/careers?panel=job-interview:${person}~${id}`, ws);
    await expect(panel.getByText(/The saved calendar entry differs/)).toBeVisible();
    await expect(panel.getByRole("button", { name: "Check booking" })).toBeVisible();
    await expect(panel.getByText(/Booked on Team/)).toHaveCount(0);
    const status = (await call("calendar.booking_status", { ids: ["linked"] })) as { version: string }[];
    db.prepare("INSERT INTO cal_booking_checks(event_id,version,observation) VALUES('linked',?,?)").run(
      status[0]!.version,
      JSON.stringify({
        checked_at: Date.now(),
        finding: "cancelled",
        all_day: false,
        guests_changed: false,
        details_changed: false,
      }),
    );
    await page.reload();
    await expect(panel.getByText("Cancelled on the original calendar")).toBeVisible();
    await page.screenshot({ path: info.outputPath("interview-mismatch.png") });
  } finally {
    db.close();
  }
});
