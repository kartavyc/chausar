import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Conversation, Workspace } from "../../src/contracts";
import { test, expect, KEYS, type Stage } from "./fixtures";
import { startEngine, type World } from "./engine";
import { caller } from "./seed";

function fixture(world: World, change: (db: DatabaseSync) => void) {
  const db = new DatabaseSync(world.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000");
    change(db);
  } finally {
    db.close();
  }
}

function saved(world: World) {
  let rows: unknown[] = [];
  fixture(world, (db) => {
    rows = db.prepare("SELECT * FROM personal_follow_up_decisions").all();
  });
  return rows;
}

async function open(page: Page) {
  const button = page.getByRole("button", { name: "My follow-ups" });
  await button.press("Enter");
  const dialog = page.getByRole("dialog", { name: "My follow-ups" });
  await expect(dialog).toBeVisible();
  return dialog;
}

async function pinned(app: Stage, ws: string, title: string) {
  const { id } = (await app.call("conversations.create", { title }, ws)) as Conversation;
  await app.call("conversations.update", { id, pinned: true }, ws);
  return id;
}

async function pairMember(world: World, ws: string, name: string) {
  const { code } = (await world.call("devices.pair_start", { role: "member", workspaces: [ws] })) as {
    code: string;
  };
  const res = await fetch(world.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  expect(res.ok).toBe(true);
  return (await res.json()).ok as { token: string; device_id: string };
}

test("Today ranks matching IDs across servers, writes only there and refuses stale or revoked sources", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Shared studio");
  const here = await app.workspace("Open studio");
  const remote = await startEngine(0, { env: { HOME: app.home, PATH: "/usr/bin:/bin" } });
  try {
    const space = ((await app.call("workspaces.list", {})) as Workspace[]).find((w) => w.id === ws)!;
    const now = Date.now();
    for (const world of [app, remote])
      fixture(world, (db) => {
        // Identical workspace, calendar, event, creation and start times on two engines.
        if (world === remote)
          db.prepare(
            "INSERT INTO workspaces(id,workspace_id,name,kind,currency,timezone,language,state,settings,created_at,updated_at) VALUES(?,?,?,'business','INR','Asia/Kolkata','en','active','{}',?,?)",
          ).run(ws, ws, space.name, space.created_at, space.updated_at);
        db.prepare(
          "INSERT INTO cal_calendars(id,workspace_id,name,timezone,is_primary,writable,created_at,updated_at) VALUES('cal_same',?,'Work calendar','UTC',1,1,?,?)",
        ).run(ws, now, now);
        db.prepare(
          "INSERT INTO cal_events(id,workspace_id,calendar_id,title,start_at,end_at,all_day,timezone,attendees,busy,state,origin,created_at,updated_at) VALUES('event_same',?,'cal_same',?,?,?,0,'UTC','[]',1,'scheduled','sync',?,?)",
        ).run(ws, world === app ? "Local review" : "Remote review", now - 60000, now + 3600000, now, now);
      });
    const member = await pairMember(remote, ws, "Remote reader");
    const { id } = (await app.call("servers.add", {
      name: "Remote desk",
      url: remote.url,
      token: member.token,
    })) as { id: string };
    await pinned(app, ws, "Pinned brief");
    await app.open(page, "/", here);
    const dialog = await open(page);
    const today = dialog.getByRole("radio", { name: "Today" });
    const items = dialog.getByRole("listitem");
    await expect(items).toHaveCount(2);
    await expect(items.first()).toContainText("Pinned brief");
    await today.press("ArrowLeft");
    await dialog.getByRole("checkbox", { name: /Remote desk/ }).press("Space");
    await today.click();
    await expect(items).toHaveCount(3);
    const there = items.filter({ hasText: "Remote review" });
    await expect(there).toContainText("Remote desk");
    await expect(there).toContainText("Shared studio");
    await there.getByRole("button", { name: "Snooze until tomorrow" }).press("Enter");
    await expect(there).toHaveCount(0);
    await expect(items.filter({ hasText: "Local review" })).toHaveCount(1);
    expect(saved(app)).toHaveLength(0);
    expect(saved(remote)).toHaveLength(1);
    expect(JSON.stringify(saved(remote))).not.toMatch(/Remote review|cal_same|event_same|Shared studio/);
    const readDecisions = async (call: World["call"]) =>
      ((await call("follow_ups.state", { refs: [] }, ws)) as { decisions: unknown[] }).decisions;
    expect(await readDecisions(caller(remote.url, member.token))).toHaveLength(1);
    expect(await readDecisions(remote.call)).toHaveLength(0);
    await dialog.getByRole("radio", { name: "History" }).click();
    await expect(there).toContainText("Snoozed until");
    await page.reload();
    await open(page);
    await dialog.getByRole("radio", { name: "History" }).click();
    await expect(there).toContainText("Snoozed until");
    await expect(items).toHaveCount(1);
    await today.click();
    fixture(app, (db) => {
      db.exec("UPDATE cal_events SET title='Changed review' WHERE id='event_same'");
    });
    await items.filter({ hasText: "Local review" }).getByRole("button", { name: "Close follow-up" }).click();
    await expect(dialog).toContainText("Could not confirm this follow-up");
    expect(saved(app)).toHaveLength(0);
    await items
      .filter({ hasText: "Changed review" })
      .getByRole("button", { name: "Close follow-up" })
      .click();
    await expect(items.filter({ hasText: "Changed review" })).toHaveCount(0);
    expect(saved(app)).toHaveLength(1);
    await page.reload();
    await open(page);
    await dialog.getByRole("radio", { name: "History" }).click();
    await expect(items).toHaveCount(2);
    fixture(app, (db) => {
      db.exec("DELETE FROM cal_events WHERE id='event_same'; DELETE FROM cal_calendars WHERE id='cal_same'");
    });
    await dialog.getByRole("button", { name: "Refresh list" }).click();
    await expect(items).toHaveCount(1);
    await expect(there).toHaveCount(1);
    const elsewhere = (await remote.call("workspaces.create", {
      name: "Remote waiting room",
      kind: "business",
    })) as {
      id: string;
    };
    await remote.call("devices.set_role", {
      id: member.device_id,
      role: "member",
      workspaces: [elsewhere.id],
    });
    await dialog.getByRole("button", { name: "Refresh list" }).click();
    await expect(there).toHaveCount(0);
    expect(saved(remote)).toHaveLength(1);
    await app.call("servers.remove", { id });
    await dialog.getByRole("button", { name: "Refresh list" }).click();
    await expect(there).toHaveCount(0);
    await expect(items).toHaveCount(0);
    expect(
      await page.evaluate(
        (host) => sessionStorage.getItem("chausar.window-workspace." + host),
        new URL(app.url).host,
      ),
    ).toBe(here);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("button", { name: "My follow-ups" })).toBeFocused();
  } finally {
    remote.stop();
  }
});

test("Personal sources, mail and notification hours in a narrow window", async ({ fresh: app, page }) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Paper team");
  const agent = (await app.call("agents.create", { name: "Meera" }, ws)) as { id: string };
  const chat = (await app.call(
    "conversations.create",
    { title: "Confidential proofs", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  await app.call("conversations.update", { id: chat.id, pinned: true }, ws);
  const now = Date.now();
  fixture(app, (db) => {
    db.prepare(
      "INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at) VALUES('mail_one',?,'gmail','Shop letters','api_key','ready','{\"id\":\"sample\"}','[]','{}',?,?)",
    ).run(ws, now, now);
    db.prepare(
      "INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,subject,group_chat,state,last_message_at,unread,created_at,updated_at) VALUES('thr_letter',?,'gmail','mail_one','letter','Return samples',0,'open',?,1,?,?)",
    ).run(ws, now, now, now);
    db.prepare(
      "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,attachments,sent_at,received_at,meta) VALUES('msg_letter',?,'thr_letter','in','Fictional','Never retain this body','[]',?,?,'{}')",
    ).run(ws, now, now);
  });
  await page.setViewportSize({ width: 360, height: 760 });
  await app.open(page, "/", ws);
  const d = await open(page);
  await expect(d.getByRole("listitem")).toHaveCount(2);
  const sources = d.getByRole("radio", { name: "Sources and alerts" });
  await sources.click();
  await d.locator("summary").filter({ hasText: "Paper team" }).press("Enter");
  const mail = d.getByRole("checkbox", { name: "Mail · Shop letters" });
  await mail.press("Space");
  await expect(mail).toBeFocused();
  const agentChoice = d.getByRole("checkbox", { name: "Agent · Meera" });
  await agentChoice.press("Space");
  await d.getByRole("radio", { name: "Today" }).click();
  await expect(d).toContainText("No follow-ups for today.");
  await sources.click();
  await d.locator("summary").filter({ hasText: "Paper team" }).press("Enter");
  await agentChoice.press("Space");
  await d.getByRole("radio", { name: "Today" }).click();
  await expect(d.getByRole("listitem")).toHaveCount(1);
  await expect(d).not.toContainText("Return samples");
  await sources.click();
  await d.locator("summary").filter({ hasText: "Paper team" }).press("Enter");
  await mail.press("Space");
  await d.getByRole("radio", { name: "Today" }).click();
  await expect(d.getByRole("listitem")).toHaveCount(2);
  fixture(app, (db) => {
    db.exec("UPDATE connections SET state='removed' WHERE id='mail_one'");
  });
  await d
    .getByRole("listitem")
    .filter({ hasText: "Return samples" })
    .getByRole("button", { name: "Close follow-up" })
    .click();
  await expect(d).toContainText("Could not confirm this follow-up");
  await expect(d.getByRole("listitem")).toHaveCount(1);
  expect(saved(app)).toHaveLength(0);
  await app.call("agents.archive", { id: agent.id }, ws);
  await expect(d).toContainText("No follow-ups for today.");
  await sources.click();
  await d.getByRole("checkbox", { name: "Pinned chats" }).press("Space");
  await d.getByRole("checkbox", { name: "Alert me in Chausar" }).press("Space");
  await d.getByLabel("Alerts from").fill("21:30");
  await d.getByLabel("Alerts until").fill("05:00");
  await expect(d.getByLabel("Alerts from")).toHaveValue("21:30");
  await page.reload();
  await open(page);
  await expect(d).toContainText("No follow-ups for today.");
  await sources.click();
  await expect(d.getByLabel("Alerts until")).toHaveValue("05:00");
  await expect(d.getByRole("checkbox", { name: "Pinned chats" })).not.toBeChecked();
  expect(await d.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  expect(await page.evaluate(() => localStorage.getItem("chausar.follow-ups.v1"))).not.toMatch(
    /Shop letters|Return samples|Confidential proofs|Never retain/,
  );
});

test("Two paired readers in the same browser have independent choices and history in Hindi", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("कागज़ स्टूडियो");
  const chat = await pinned(app, ws, "नमूने भेजें");
  await page.setViewportSize({ width: 360, height: 760 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  const first = await pairMember(app, ws, "Asha"),
    second = await pairMember(app, ws, "Ravi");
  const d = page.getByRole("dialog", { name: "मेरे फ़ॉलो-अप" });
  async function enter(token: string) {
    await page.goto("about:blank");
    await page.goto(app.url + "/#token=" + token);
    await page.getByRole("button", { name: "मेरे फ़ॉलो-अप" }).press("Enter");
  }
  await enter(first.token);
  await d.getByRole("button", { name: "फ़ॉलो-अप बंद करें" }).press("Enter");
  await expect(d).toContainText("आज कोई फ़ॉलो-अप नहीं है।");
  await d.getByRole("radio", { name: "स्रोत और सूचनाएँ" }).click();
  await d.getByRole("checkbox", { name: "मीटिंग" }).press("Space");
  await enter(second.token);
  await expect(d.getByRole("listitem")).toContainText("नमूने भेजें");
  expect(await d.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await d.getByRole("radio", { name: "स्रोत और सूचनाएँ" }).click();
  await expect(d.getByRole("checkbox", { name: "मीटिंग" })).toBeChecked();
  await d.getByRole("radio", { name: "इतिहास" }).click();
  await expect(d).toContainText("हाल में कोई फ़ैसला नहीं लिया गया।");
  await page.evaluate(() => {
    // A new window without these browser keys still reads the first member's server decision.
    for (const key of Object.keys(localStorage)) {
      if (key.startsWith("chausar.follow-ups.")) localStorage.removeItem(key);
    }
  });
  await app.call("conversations.update", { id: chat, pinned: false }, ws);
  await enter(first.token);
  await d.getByRole("radio", { name: "इतिहास" }).click();
  await expect(d.getByRole("listitem")).toContainText("नमूने भेजें");
  expect(saved(app)).toHaveLength(1);
  const owner = (await app.call("follow_ups.state", { refs: [] }, ws)) as { decisions: unknown[] };
  expect(owner.decisions).toEqual([]);
  const other = await app.workspace("Other studio");
  await app.call("devices.set_role", { id: first.device_id, role: "member", workspaces: [other] });
  await expect(d.getByText("नमूने भेजें")).toHaveCount(0);
});

test("In-app alerts respect notification hours and never contain source text", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Alert team");
  await app.call(
    "briefings.settings_save",
    {
      morning: false,
      evening: false,
      morning_at: "08:00",
      evening_at: "18:00",
      quiet_from: "00:00",
      quiet_to: "00:00",
    },
    ws,
  );
  await page.clock.setFixedTime(new Date("2030-01-09T15:00:00Z")); // 20:30 in this browser.
  await app.open(page, "/", ws);
  const d = await open(page);
  await d.getByRole("radio", { name: "Sources and alerts" }).click();
  await d.getByRole("checkbox", { name: "Alert me in Chausar" }).click();
  await pinned(app, ws, "Confidential stationery");
  await d.getByRole("radio", { name: "Today" }).click();
  await expect(d.getByRole("listitem")).toContainText("Confidential stationery");
  const note = page.getByText("You have follow-ups on Home.", { exact: true });
  await expect(note).toHaveCount(0);
  await d.getByRole("radio", { name: "Sources and alerts" }).click();
  await d.getByLabel("Alerts until").fill("21:00");
  await expect(note).toBeVisible();
  await expect(page.locator(".toasts")).not.toContainText("Confidential stationery");
});
