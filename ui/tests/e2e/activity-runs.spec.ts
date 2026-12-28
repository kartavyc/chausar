import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

test.use({ timezoneId: "America/New_York" });

// This local day is 23 hours long. Both midnights differ from UTC midnight.
const day = "2024-03-10";
const from = Date.parse("2024-03-10T05:00:00Z");
const before = Date.parse("2024-03-11T04:00:00Z");
const activity = "/activity?view=runs";
const runLink = (id: string) => `${activity}&panel=${encodeURIComponent(`run:${id}`)}`;

async function agentChat(app: Stage, workspace: string, name: string) {
  const agent = (await app.call("agents.create", { name }, workspace)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: `${name} chat`, agent_ids: [agent.id] },
    workspace,
  )) as Conversation;
  return { workspace, agent, chat };
}

type RunSeed = { title: string; state: "failed" | "waiting"; updatedAt: number };

function seedRuns(
  app: Stage,
  { workspace, agent, chat }: Awaited<ReturnType<typeof agentChat>>,
  rows: RunSeed[],
) {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const prefix = randomUUID().replaceAll("-", "").slice(0, 28);
  try {
    // Historical timestamps and ties are seeded in the throwaway home. The engine serves the actual reads.
    db.exec("PRAGMA busy_timeout = 4000; BEGIN");
    const insert = db.prepare(
      `INSERT INTO runs (id, workspace_id, conversation_id, agent_id, root_run_id, depth, kind, title,
                         state, budget, choice, autonomy, actor, created_at, started_at, ended_at, updated_at)
       VALUES (?, ?, ?, ?, ?, 0, 'chat', ?, ?, '{}', '{}', 'prepare', '{"kind":"owner"}', ?, ?, ?, ?)`,
    );
    const runs = rows.map(({ title, state, updatedAt }, index) => {
      const id = `run_${prefix}${index.toString(16).padStart(4, "0")}`;
      insert.run(
        id,
        workspace,
        chat.id,
        agent.id,
        id,
        title,
        state,
        from - 60_000,
        updatedAt - 1,
        state === "waiting" ? null : updatedAt,
        updatedAt,
      );
      return { id, title };
    });
    db.exec("COMMIT");
    return runs;
  } finally {
    db.close();
  }
}

async function openDesktop(
  page: Page,
  app: Stage,
  workspace: string,
  { token = app.token, language = "en", path = "/activity" } = {},
) {
  await page.addInitScript(
    ({ url, token, workspace, language }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, workspace);
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    },
    { url: app.url, token, workspace, language },
  );
  await page.goto(app.url + path);
}

async function chooseStatus(page: Page, label: string, option: string) {
  await page.getByRole("combobox", { name: label, exact: true }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

test("Activity filters and pages real run history by agent, status and local day on desktop", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Sample inventory desk");
  const reviewer = await agentChat(app, ws, "Supply reviewer");
  const counter = await agentChat(app, ws, "Stock counter");
  const matches = Array.from({ length: 26 }, (_, i) => ({
    title: `Supply review ${i + 1}`,
    state: "failed" as const,
    updatedAt: i === 0 ? from : before - 1,
  }));
  const waiting = "Waiting for the sample manifest";
  const [oldest] = seedRuns(app, reviewer, [
    ...matches,
    { title: waiting, state: "waiting", updatedAt: from },
    { title: "Previous local day", state: "failed", updatedAt: from - 1 },
    { title: "Next local day", state: "failed", updatedAt: before },
  ]);
  seedRuns(app, counter, [{ title: "Separate stock check", state: "failed", updatedAt: from }]);

  await page.setViewportSize({ width: 1440, height: 960 });
  await openDesktop(page, app, ws);
  await page.getByRole("radio", { name: "Agent runs", exact: true }).click();
  await expect(page).toHaveURL(app.url + activity);
  await page.getByRole("combobox", { name: "Agent", exact: true }).click();
  await page.getByRole("option", { name: reviewer.agent.name, exact: true }).click();
  await chooseStatus(page, "Status", "Failed");
  await page.getByLabel("Updated from", { exact: true }).fill(day);
  await page.getByLabel("Updated through", { exact: true }).fill(day);

  const results = page.getByRole("region", { name: "Run results", exact: true });
  const links = results.getByRole("link");
  const firstPage = matches
    .slice(1)
    .reverse()
    .map(({ title }) => title);
  const older = results.getByRole("button", { name: "Older runs", exact: true });
  const newer = results.getByRole("button", { name: "Newer runs", exact: true });
  await expect(links).toHaveText(firstPage);
  await expect(newer).toBeDisabled();
  await older.click();
  await expect(links).toHaveText([oldest!.title]);
  await expect(older).toBeDisabled();

  await chooseStatus(page, "Status", "Waiting");
  await expect(links).toHaveText([waiting]);
  await expect(results.getByRole("navigation", { name: "Run pages" })).toHaveCount(0);
  await chooseStatus(page, "Status", "Failed");
  await expect(links).toHaveText(firstPage);
  await older.click();
  const selected = results.getByRole("link", { name: oldest!.title, exact: true });
  const target = runLink(oldest!.id);
  await expect(selected).toHaveAttribute("href", target);
  await selected.click();
  await expect(page).toHaveURL(app.url + target);
  const panel = page.getByRole("complementary", { name: "Details", exact: true });
  await expect(panel.getByRole("heading", { name: "How this was made" })).toBeVisible();
  await expect(panel.getByText("Did not work", { exact: true })).toBeVisible();
  await expect(panel.locator(`time[datetime="${new Date(from - 1).toISOString()}"]`)).toBeVisible();
  await expect(panel.getByRole("link", { name: "Open chat", exact: true })).toHaveAttribute(
    "href",
    `/chat/${reviewer.chat.id}`,
  );
});

test("Activity recovers from empty filters and keeps run history workspace-scoped in narrow Hindi desktop", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Sample parcel desk");
  const elsewhere = await app.workspace("Separate parcel desk");
  const local = await agentChat(app, ws, "पार्सल जाँच");
  const remote = await agentChat(app, elsewhere, "Partner parcel checker");
  const today = "पार्सल की समीक्षा";
  const previous = "पहले की समीक्षा";
  seedRuns(app, local, [
    { title: previous, state: "failed", updatedAt: from - 1 },
    { title: today, state: "waiting", updatedAt: from },
  ]);
  const [hidden] = seedRuns(app, remote, [
    { title: "Partner parcel review", state: "failed", updatedAt: from },
  ]);
  expect(await app.call("runs.list", {}, elsewhere)).toMatchObject([hidden]);
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  const pairing = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Sample review desktop" }),
  });
  expect(pairing.ok).toBe(true);
  const {
    ok: { token },
  } = (await pairing.json()) as { ok: { token: string } };

  await page.setViewportSize({ width: 390, height: 844 });
  await openDesktop(page, app, ws, { token, language: "hi", path: activity });
  await expect(page.getByRole("heading", { name: "गतिविधि", exact: true })).toBeVisible();
  const filters = page.getByRole("group", { name: "रन फ़िल्टर करें", exact: true });
  const results = page.getByRole("region", { name: "रन के नतीजे", exact: true });
  const links = results.getByRole("link");
  await expect(links).toHaveText([today, previous]);
  await filters.getByRole("combobox", { name: "एजेंट", exact: true }).click();
  await expect(page.getByRole("option", { name: remote.agent.name, exact: true })).toHaveCount(0);
  await page.getByRole("option", { name: local.agent.name, exact: true }).click();
  const start = filters.getByLabel("इस तारीख से अपडेट हुए", { exact: true });
  const end = filters.getByLabel("इस तारीख तक अपडेट हुए", { exact: true });
  await start.fill(day);
  await end.fill(day);
  await expect(links).toHaveText([today]);
  await expect(filters.getByText("तारीखें इस डिवाइस के समय क्षेत्र के अनुसार हैं।")).toBeVisible();
  expect(await filters.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);

  await chooseStatus(page, "हालत", "विफल");
  await expect(results.getByRole("status")).toHaveText("इन फ़िल्टर से कोई रन नहीं मिला।");
  await filters.getByRole("button", { name: "फ़िल्टर हटाएँ", exact: true }).click();
  await expect(start).toHaveValue("");
  await expect(end).toHaveValue("");
  await expect(links).toHaveText([today, previous]);

  await page.goto(app.url + runLink(hidden!.id));
  const detail = page.getByRole("dialog").filter({ has: page.getByRole("heading", { name: "यह कैसे बना" }) });
  await expect(detail.getByRole("alert")).toBeVisible();
  await expect(detail).not.toContainText(hidden!.title);
  await expect(detail).not.toContainText(remote.agent.name);
});
