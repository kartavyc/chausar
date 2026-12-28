import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, Pairing, Workspace } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

const activity = "/activity";
const end = "2024-03-11";
const timezone = "America/New_York";

async function seedWorkspace(app: Stage, name: string, agentName: string) {
  const { id: workspace } = (await app.call("workspaces.create", {
    name,
    kind: "business",
    timezone,
  })) as Workspace;
  const agent = (await app.call("agents.create", { name: agentName }, workspace)) as Agent;
  const chat = (await app.call("conversations.create", { agent_ids: [agent.id] }, workspace)) as Conversation;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const message = db.prepare(
      `INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
       VALUES(?,?,?,?,?,'complete',?,'Sample inventory note',?,?)`,
    );
    const run = db.prepare(
      `INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,
                        budget,choice,autonomy,actor,created_at,updated_at)
       VALUES(?,?,?,?,?,0,'chat','Sample review',?,'{}','{}','prepare','{"kind":"owner"}',?,?)`,
    );
    const input = db.prepare("INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,'message',?,'',?)");
    for (const [stamp, state] of [
      ["2024-03-10T04:59:00Z", "done"], // March 9 in the workspace.
      ["2024-03-12T03:58:00Z", "blocked"], // March 11 in the workspace.
      ["2024-03-12T04:00:00Z", "over_budget"], // March 12 in the workspace.
    ] as const) {
      const at = Date.parse(stamp);
      const msg = `msg_${randomUUID().replaceAll("-", "")}`;
      const id = `run_${randomUUID().replaceAll("-", "")}`;
      message.run(msg, workspace, chat.id, "owner", null, null, at, at);
      run.run(id, workspace, chat.id, agent.id, id, state, at, at);
      input.run(id, msg, at);
      if (state === "done") {
        const reply = `msg_${randomUUID().replaceAll("-", "")}`;
        message.run(reply, workspace, chat.id, "agent", agent.id, id, at + 1000, at + 1000);
      }
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return workspace;
}

async function openDesktop(page: Page, app: Stage, workspace: string, language = "en", token = app.token) {
  await page.addInitScript(
    ({ url, token, workspace, language }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, workspace);
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    },
    { url: app.url, token, workspace, language },
  );
  await page.goto(app.url + activity);
}

test("Activity recap can retry a failed read and reports the chosen days in the workspace time zone", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const workspace = await seedWorkspace(app, "Sample inventory desk", "Supply reviewer");
  await seedWorkspace(app, "Separate inventory desk", "Other warehouse reviewer");
  const failure = Promise.withResolvers<void>();
  let held = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage(async (message) => {
      const frame = JSON.parse(String(message));
      if (!held && frame.op === "conversations.recap") {
        held = true;
        await failure.promise;
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "internal", message: "Synthetic failure" } }),
        );
      } else {
        server.send(message);
      }
    });
  });

  await openDesktop(page, app, workspace);
  await page.getByRole("radio", { name: "Personal recap", exact: true }).click();
  await expect(page).toHaveURL(app.url + activity + "?view=recap");
  await expect(page.getByRole("main").getByRole("status", { name: "Loading" })).toBeVisible();
  failure.resolve();
  const alert = page.getByRole("alert").filter({ hasText: "Could not load your recap." });
  await alert.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(page.getByText("No personal activity in this period.")).toBeVisible();

  await page.getByRole("button", { name: "7 days", exact: true }).click();
  await expect(page.getByRole("spinbutton", { name: "Days to include" })).toHaveValue("7");
  const date = page.getByLabel("Through date", { exact: true });
  await date.fill(end);
  const totals = page.getByRole("region", { name: "Your totals" });
  const amount = (label: string) => totals.locator("div").filter({ hasText: label }).locator("dd");
  await expect(amount("Messages you sent")).toHaveText("2");
  await expect(amount("Agent replies")).toHaveText("1");
  await expect(amount("Open runs")).toHaveText("1");
  await expect(amount("Runs stopped")).toHaveText("0");
  await expect(page.getByText(timezone, { exact: false })).toBeVisible();
  const agents = page.getByRole("region", { name: "Activity by agent" });
  await expect(agents.getByRole("heading", { name: "Supply reviewer" })).toBeVisible();
  await expect(agents.getByRole("heading", { name: "Other warehouse reviewer" })).toHaveCount(0);

  await page.getByText("Show daily counts", { exact: true }).press("Enter");
  const daily = page.getByRole("table", { name: "Daily message counts" });
  await expect(daily.getByRole("row")).toHaveCount(8);
  for (const [day, count] of [
    ["2024-03-09", "1"],
    ["2024-03-10", "0"],
    [end, "1"],
  ] as const) {
    await expect(
      daily
        .getByRole("row")
        .filter({ has: page.locator(`time[datetime="${day}"]`) })
        .getByRole("cell"),
    ).toHaveText(count);
  }
  await page.getByRole("spinbutton", { name: "Days to include" }).fill("1");
  await expect(amount("Messages you sent")).toHaveText("1");
  await expect(amount("Agent replies")).toHaveText("0");
  await date.fill("2024-03-12");
  await expect(amount("Runs stopped")).toHaveText("1");
  await expect(amount("Open runs")).toHaveText("0");
  await date.fill("2099-12-31");
  await expect(date).toHaveAttribute("aria-invalid", "true");
  await expect(totals).toHaveCount(0);
  await page.getByRole("button", { name: "Today", exact: true }).click();
  await expect(date).toHaveValue("");
  await expect(page.getByText("No personal activity in this period.")).toBeVisible();
});

test("A viewer sees an empty personal recap in Hindi even when the workspace has owner activity", async ({
  page,
  fresh: app,
}) => {
  const workspace = await seedWorkspace(app, "Sample parcel desk", "पार्सल जाँच");
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [workspace],
  })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Sample viewer desktop" }),
  });
  expect(paired.ok).toBe(true);
  const {
    ok: { token },
  } = (await paired.json()) as { ok: { token: string } };
  await page.setViewportSize({ width: 390, height: 844 });
  await openDesktop(page, app, workspace, "hi", token);
  await page.getByRole("radio", { name: "आपकी गतिविधि का सार", exact: true }).click();
  await page.getByLabel("इस तारीख तक", { exact: true }).fill(end);
  await expect(page.getByText("इस अवधि में आपकी कोई गतिविधि नहीं है।")).toBeVisible();
  await expect(page.getByRole("region", { name: "हर एजेंट की गतिविधि" })).toHaveCount(0);
});
