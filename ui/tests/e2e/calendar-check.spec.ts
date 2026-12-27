import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

test("Agenda checks only the chosen booking and never changes or rebooks it", async ({ app, page }, info) => {
  const ws = await app.workspace("Scheduling");
  const now = Date.now();
  const start = now + 86400000;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const calls: { id: string; version: string }[] = [];
  const unexpected: string[] = [];
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare(
      `INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at) VALUES('office',?,'outlook_calendar','Office','api_key','ready','{"id":"fake","name":"Example"}','[]','{"base_url":"http://127.0.0.1:1"}',?,?)`,
    ).run(ws, now, now);
    db.prepare(
      `INSERT INTO cal_calendars(id,workspace_id,connection_id,external_id,name,timezone,is_primary,writable,created_at,updated_at) VALUES('work',?,'office','work-calendar','Work','UTC',1,1,?,?)`,
    ).run(ws, now, now);
    db.prepare(
      `INSERT INTO cal_events(id,workspace_id,calendar_id,external_id,title,start_at,end_at,all_day,timezone,attendees,busy,state,origin,created_at,updated_at) VALUES('entry',?,'work','external-reference','Portfolio review',?,?,0,'UTC','[]',1,'scheduled','sync',?,?)`,
    ).run(ws, start, start + 3600000, now, now);
    await app.call(
      "calendar.book",
      { title: "Internal planning", start_at: start + 10800000, duration_minutes: 20, key: "local-only" },
      ws,
    );
    // Stored results and access come from the real engine. Only the direct
    // provider lookup is simulated, without credentials or a provider session.
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const msg = JSON.parse(String(raw));
        if (
          [
            "calendar.book",
            "calendar.move",
            "calendar.cancel",
            "calendar.sync",
            "calendar.refresh_list",
          ].includes(msg.op)
        )
          unexpected.push(msg.op);
        if (msg.op !== "calendar.check_booking") return host.send(raw);
        calls.push(msg.input);
        if (calls.length === 4)
          return socket.send(
            JSON.stringify({ id: msg.id, error: { code: "unavailable", message: "Simulated offline" } }),
          );
        const last = {
          checked_at: Date.now(),
          finding: calls.length === 3 ? "cancelled" : "changed",
          all_day: calls.length === 2,
          moved_start: calls.length === 1 ? start + 3600000 : null,
          moved_end: calls.length === 1 ? start + 7200000 : null,
          guests_changed: calls.length === 1,
          details_changed: calls.length === 2,
        };
        db.prepare(
          "INSERT OR REPLACE INTO cal_booking_checks(event_id,version,observation) VALUES(?,?,?)",
        ).run("entry", msg.input.version, JSON.stringify(last));
        socket.send(JSON.stringify({ id: msg.id, ok: { ...msg.input, saved_mismatch: false, last } }));
      });
      host.onMessage((raw) => socket.send(raw));
    });
    await app.open(page, "/calendar?view=agenda", ws);
    await expect(page.getByText("Internal planning")).toBeVisible();
    const check = page.getByRole("button", { name: "Check booking", exact: true });
    await expect(check).toHaveCount(1);
    expect(calls).toEqual([]);
    await check.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByText(/Calendar time ·/)).toBeVisible();
    await expect(page.getByText("The guest list changed.")).toBeVisible();
    expect(calls).toEqual([{ id: "entry", version: expect.any(String) }]);
    await page.screenshot({ path: info.outputPath("booking-desktop.png") });
    await page.reload();
    await expect(page.getByText(/Calendar time ·/)).toBeVisible();
    expect(calls).toHaveLength(1);
    await check.click();
    await expect(page.getByText(/All-day event/)).toBeVisible();
    await expect(page.getByText(/Calendar time ·/)).toHaveCount(0);
    await check.click();
    await expect(page.getByText("Cancelled on the original calendar")).toBeVisible();
    await page.reload();
    await expect(page.getByText("Cancelled on the original calendar")).toBeVisible();
    await check.click();
    await expect(page.getByText(/Couldn’t verify/)).toBeVisible();
    await page.setViewportSize({ width: 390, height: 844 });
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi", scheme: "dark" }));
    });
    await page.reload();
    await expect(page.getByText("मूल कैलेंडर में रद्द हो गया है")).toBeVisible();
    await expect(page.getByRole("button", { name: "बुकिंग जाँचें" })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("booking-phone-hi.png") });
    expect(calls).toHaveLength(4);
    expect(unexpected).toEqual([]);
    expect(db.prepare("SELECT state,start_at FROM cal_events WHERE id='entry'").get()).toEqual({
      state: "scheduled",
      start_at: start,
    });
  } finally {
    db.close();
  }
});
