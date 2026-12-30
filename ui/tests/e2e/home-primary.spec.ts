import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Agent, PrimaryAgent, DailyUpdate } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import { caller } from "./seed";

async function studio(app: Stage) {
  const ws = await app.workspace("Studio Blue");
  await app.call(
    "briefings.settings_save",
    {
      morning: false,
      morning_at: "08:00",
      evening: false,
      evening_at: "18:00",
      quiet_from: "00:00",
      quiet_to: "00:00",
    },
    ws,
  );
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const agent = (await app.call("agents.create", { name: "Meera" }, ws)) as Agent;
  const day = new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Kolkata" }).format(new Date());
  const promise = (await app.call(
    "objects.create",
    { type: "commitment", fields: { title: "Deliver the print samples", due_on: day } },
    ws,
  )) as { id: string };
  const customer = (await app.call(
    "objects.create",
    { type: "customer", fields: { name: "Studio Olive" } },
    ws,
  )) as { id: string };
  await app.call(
    "objects.create",
    {
      type: "opportunity",
      fields: { title: "Spring catalogue", customer: customer.id, expected_close: day },
    },
    ws,
  );
  const read = () => app.call("briefings.primary", {}, ws) as Promise<PrimaryAgent>;
  const save = (id: string, daily: number, expected: number) =>
    app.call("briefings.primary_save", { agent_id: id, daily, expected }, ws);
  return { ws, lead, agent, promise, read, save };
}

test("Home selects a primary, keeps old drafts and prepares an unsent request from live evidence", async ({
  page,
  app,
  context,
}, info) => {
  const { ws, agent, lead, read, save } = await studio(app);
  const other = await app.workspace("Other shop");
  const seen: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      seen.push(JSON.parse(raw.toString()).op);
      server.send(raw);
    });
  });
  await app.open(page, "/", ws);
  const primary = page.getByRole("button", { name: "Primary agent and daily updates" });
  const box = page.locator("textarea[data-message]");
  const section = page.getByRole("region", { name: "Daily updates" });
  await expect(primary).toBeVisible();
  await expect(section).toHaveCount(0);
  await box.fill("Keep this draft with the lead");
  await primary.click();
  const dialog = page.getByRole("dialog", { name: "Primary agent and daily updates" });
  await dialog.getByRole("combobox").click();
  await page.getByRole("option", { name: "Meera" }).click();
  await dialog.getByRole("radio", { name: "Up to 1" }).click();
  await page.screenshot({ path: info.outputPath("choose.png"), animations: "disabled" });
  await dialog.getByRole("button", { name: "Save changes" }).click();
  await expect(section.getByRole("listitem")).toHaveCount(1);
  await expect(box).toHaveValue("Keep this draft with the lead");
  await expect(primary).toHaveAccessibleName("Primary agent · Meera Primary agent and daily updates");
  await expect(primary).toHaveAccessibleDescription("Draft for Chausar");
  expect((await read()).agent_id).toBe(agent.id);
  expect(((await app.call("briefings.primary", {}, other)) as PrimaryAgent).daily).toBe(0);
  const second = await context.newPage();
  await app.open(second, "/", ws);
  await expect(second.getByRole("region", { name: "Daily updates" })).toContainText(
    "Deliver the print samples",
  );
  await section.getByRole("button", { name: "Draft for Meera" }).click();
  await expect(box).toHaveValue(/What’s left/);
  await expect(box).not.toHaveValue(/Deliver the print samples/);
  await expect(
    page.getByRole("button", { name: /Attached source.*Deliver the print samples/ }),
  ).toBeVisible();
  await expect(primary).toContainText("Meera");
  await expect(second.locator("textarea[data-message]")).toHaveValue(/What’s left/);
  await page.screenshot({ path: info.outputPath("draft.png"), animations: "disabled" });
  await box.fill("What is still due?");
  await page.reload();
  await expect(box).toHaveValue("What is still due?");
  await expect(primary).toContainText("Meera");
  await page.getByRole("button", { name: /Saved drafts \(1\)/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Open" }).click();
  await expect(box).toHaveValue("Keep this draft with the lead");
  await expect(page.getByText("Attached source")).toHaveCount(0);
  await expect(primary).toHaveAccessibleDescription("Draft for Chausar");
  await section.getByRole("button", { name: "Dismiss update" }).click();
  await expect(section).toHaveCount(0);
  await expect(second.getByRole("region", { name: "Daily updates" })).toHaveCount(0);
  await save(lead.id, 1, 1);
  await save(agent.id, 3, 2);
  await expect(section).toContainText("Spring catalogue");
  await expect(section).not.toContainText("Deliver the print samples");
  await section.getByRole("button", { name: /Spring catalogue/ }).click();
  await expect(page).toHaveURL(/record(%3A|:)oppo_/);
  expect(
    seen.filter((op) =>
      [
        "agents.ask",
        "messages.send",
        "inbox.draft",
        "inbox.send",
        "conversations.create",
        "insights.act",
        "insights.scan",
      ].includes(op),
    ),
  ).toEqual([]);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await second.close();
});

test("Hindi on a phone, snooze and resume, then lose owner access with the chooser open", async ({
  page,
  app,
}, info) => {
  const { ws, agent, save } = await studio(app);
  await save(agent.id, 3, 0);
  const { code } = (await app.call("devices.pair_start", { role: "owner", every: true })) as { code: string };
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Test device" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string; device_id: string } };
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(
    ([host, workspace]) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" }));
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host!]: workspace }));
      sessionStorage.setItem("chausar.window-workspace." + host, workspace!);
    },
    [new URL(app.url).host, ws],
  );
  await page.goto(app.url + "/#token=" + ok.token);
  const primary = page.getByRole("button", { name: "मुख्य एजेंट और रोज़ के सुझाव" });
  const section = page.getByRole("region", { name: "रोज़ के सुझाव" });
  await expect(section.getByRole("listitem")).toHaveCount(2);
  await page.screenshot({ path: info.outputPath("hindi-phone.png"), animations: "disabled" });
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
  ).toBeLessThanOrEqual(1);
  await primary.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("एजेंट");
  await page.screenshot({ path: info.outputPath("hindi-settings.png"), animations: "disabled" });
  expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await dialog.getByRole("button", { name: "कल तक रोकें" }).click();
  await dialog.getByRole("button", { name: "बदलाव सहेजें" }).click();
  await expect(section).toHaveCount(0);
  await primary.click();
  await dialog.getByRole("button", { name: "सुझाव फिर शुरू करें" }).click();
  await dialog.getByRole("button", { name: "बदलाव सहेजें" }).click();
  await expect(section.getByRole("listitem")).toHaveCount(2);
  await primary.click();
  await app.call("devices.set_role", { id: ok.device_id, role: "member", workspaces: [ws] });
  await expect(dialog).toHaveCount(0);
  await expect(primary).toHaveCount(0);
  await expect(section).toHaveCount(0);
  await expect(caller(app.url, ok.token)("briefings.updates", { expected: 3 }, ws)).rejects.toThrow();
});

test("no stale draft goes to the lead when the selected agent disappears or evidence is settled", async ({
  page,
  app,
}) => {
  const { ws, agent, promise, save } = await studio(app);
  await save(agent.id, 1, 0);
  await app.open(page, "/", ws);
  const box = page.locator("textarea[data-message]");
  await page.getByRole("button", { name: "Draft for Meera" }).click();
  await expect(box).toHaveValue(/What’s left/);
  await app.call("objects.move", { id: promise.id, event: "complete" }, ws);
  await expect(page.getByText(/^This update is no longer available\./)).toBeVisible();
  await box.press("Enter");
  await expect(box).toHaveValue(/What’s left/);
  await app.call("agents.update", { id: agent.id, hidden: true }, ws);
  await expect(page.getByText(/This draft’s agent is unavailable/)).toBeVisible();
  await box.fill("");
  await expect(page.getByText(/Choose an active primary agent/)).toBeVisible();
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("the live inbox suppresses automatic, handled and opted-out conversations", async ({ app }) => {
  const { ws, agent, save } = await studio(app);
  await save(agent.id, 3, 0);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  db.exec("PRAGMA busy_timeout=4000");
  const at = Date.now() - 26 * 3600000;
  try {
    for (const id of ["valid", "closed", "auto", "optout", "waiting"]) {
      db.prepare(
        "INSERT INTO inbox_people(id,workspace_id,name,opted_out_at,created_at,updated_at) VALUES(?,?,?,?,?,?)",
      ).run(id, ws, "Customer", id === "optout" ? at : null, at, at);
      db.prepare(
        "INSERT INTO inbox_identities(id,workspace_id,person_id,channel,address,created_at) VALUES(?,?,?,'mail',?,?)",
      ).run(id, ws, id, id + "@example.test", at);
      db.prepare(
        "INSERT INTO inbox_threads(id,workspace_id,channel,external_thread,subject,person_id,group_chat,state,last_inbound_at,last_message_at,unread,created_at,updated_at) VALUES(?,?,'mail',?,?,?,0,?,?,?,1,?,?)",
      ).run(
        "thr_" + id,
        ws,
        id,
        "Question " + id,
        id,
        id === "closed" || id === "waiting" ? id : "open",
        at,
        at,
        at,
        at,
      );
      db.prepare(
        "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,identity_id,text,attachments,sent_at,received_at,meta) VALUES(?,?,?,'in',?,?,'Private message body','[]',?,?,?)",
      ).run("msg_" + id, ws, "thr_" + id, id, id, at, at, id === "auto" ? '{"precedence":"bulk"}' : "{}");
      db.prepare("INSERT INTO insight_threads(thread_id,workspace_id,last_in) VALUES(?,?,?)").run(
        "thr_" + id,
        ws,
        at,
      );
    }
    const updates = () => app.call("briefings.updates", { expected: 1 }, ws) as Promise<DailyUpdate[]>;
    const shown = await updates();
    expect(shown.filter((i) => i.kind === "reply").map((i) => i.source_id)).toEqual(["thr_valid"]);
    expect(JSON.stringify(shown)).not.toContain("Private message body");
    await app.call("inbox.close", { thread_id: "thr_valid" }, ws);
    expect((await updates()).some((i) => i.kind === "reply")).toBe(false);
  } finally {
    db.close();
  }
});

test("a source stays visible and removable, never follows a new draft or a different agent", async ({
  page,
  app,
  context,
}) => {
  const { ws, agent, lead, promise, save } = await studio(app);
  const other = await app.workspace("Another studio");
  await save(agent.id, 1, 0);
  const proposed: string[] = [];
  const rooms: string[][] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(raw.toString());
      if (frame.op === "conversations.create") rooms.push(frame.input.agent_ids);
      if (frame.op === "messages.send") {
        proposed.push(frame.input.text);
        // Inspect the user's explicit submission without delivering any message.
        socket.send(
          JSON.stringify({
            id: frame.id,
            error: { code: "denied", message: "Test stopped before delivery" },
          }),
        );
      } else server.send(raw);
    });
  });
  await app.open(page, "/", ws);
  const box = page.locator("textarea[data-message]");
  await page.getByRole("button", { name: "Draft for Meera" }).click();
  const attached = page.getByText("Attached source");
  await expect(attached).toBeVisible();
  await box.press("Enter");
  await expect.poll(() => proposed.length).toBe(1);
  await expect(attached).toBeVisible();
  expect(rooms).toEqual([[agent.id]]);
  expect(proposed[0]).toContain(promise.id);
  expect(proposed[0]).not.toContain("Deliver the print samples");
  const second = await context.newPage();
  await app.open(second, "/", other);
  await expect(second.getByRole("button", { name: "Primary agent and daily updates" })).toBeVisible();
  await expect(second.getByText("Attached source")).toHaveCount(0);
  await expect(second.locator("textarea[data-message]")).toHaveValue("");
  await second.close();
  await page.getByRole("button", { name: "Primary agent and daily updates" }).click();
  await save(lead.id, 1, 1);
  await expect(page.getByRole("dialog")).toContainText("Another window changed these settings");
  await expect(page.getByRole("button", { name: "Save changes" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(page.getByText(/^This update is no longer available\./)).toBeVisible();
  await box.press("Enter");
  await expect(box).toHaveValue(/What’s left/);
  expect(proposed).toHaveLength(1);
  await page.getByRole("button", { name: "Remove source" }).click();
  await box.fill("Review the next delivery");
  await box.press("Enter");
  await expect.poll(() => proposed.length).toBe(2);
  expect(proposed[1]).toBe("Review the next delivery");
  await expect(box).toHaveValue("Review the next delivery");
  await page.getByRole("button", { name: "Set aside", exact: true }).click();
  await expect(page.getByRole("button", { name: "Primary agent and daily updates" })).toContainText(
    "Chausar",
  );
  await box.fill("New request");
  await box.press("Enter");
  await expect.poll(() => proposed.length).toBe(3);
  expect(rooms.at(-1)).toEqual([lead.id]);
  expect(proposed.at(-1)).toBe("New request");
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("an engine restart keeps the cap until the next workspace day", async ({ page, fresh }) => {
  const { ws, agent, save } = await studio(fresh);
  await save(agent.id, 1, 0);
  const tomorrow = new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Kolkata" }).format(
    new Date(Date.now() + 86400000),
  );
  await fresh.call(
    "objects.create",
    { type: "commitment", fields: { title: "Next proof", due_on: tomorrow } },
    ws,
  );
  await fresh.open(page, "/", ws);
  await page.getByRole("button", { name: "Look around first" }).click();
  const section = page.getByRole("region", { name: "Daily updates" });
  await expect(section).toContainText("Deliver the print samples");
  await section.getByRole("button", { name: "Dismiss update" }).click();
  await expect(section).toHaveCount(0);
  await page.goto("about:blank");
  await fresh.kill();
  await fresh.restart();
  expect(await fresh.call("briefings.updates", { expected: 1 }, ws)).toEqual([]);
  // A release engine always uses the real clock. Once the test process has
  // exited, move its one spent slot to yesterday. Kolkata has no DST. Keep
  // the dismissal and fingerprint, so only new evidence can appear today.
  await fresh.kill();
  const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
  try {
    const aged = db
      .prepare(
        `UPDATE briefing_updates
       SET day=date(day,'-1 day'), shown_at=shown_at-86400000,
           reset_at=reset_at-86400000, updated_at=updated_at-86400000
       WHERE workspace_id=? AND state='dismissed'`,
      )
      .run(ws);
    expect(aged.changes).toBe(1);
  } finally {
    db.close();
  }
  await fresh.restart();
  await fresh.open(page, "/", ws);
  await expect(section).toContainText("Next proof");
  await expect(section).not.toContainText("Deliver the print samples");
});
