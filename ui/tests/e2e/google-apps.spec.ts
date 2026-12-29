import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import type { Connection, ConnectStep, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const auth = "https://www.googleapis.com/auth/";
const guardedOps = new Set([
  "connections.start",
  "connections.finish",
  "connections.test",
  "connections.repair",
  "connections.remove",
  "connections.gmail_check",
  "mcp.add",
  "mcp.sign_in",
  "mcp.test",
  "mcp.app_linked",
  "mcp.app_sign_in",
]);

type SeedAccount = {
  id: string;
  connector: string;
  label: string;
  state: string;
  email: string;
  scopes: string[];
  belongs?: { type: string; id: string; title: string };
  orphaned?: boolean;
};

/** Observe RPC traffic without mocking the engine, and trap any browser tab launch. */
async function watchActions(page: Page) {
  const ops: string[] = [];
  await page.addInitScript(() => {
    window.open = (url) => {
      const prior = JSON.parse(sessionStorage.getItem("__google_apps_opened") ?? "[]") as string[];
      prior.push(String(url ?? ""));
      sessionStorage.setItem("__google_apps_opened", JSON.stringify(prior));
      return null;
    };
  });
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      try {
        const msg = JSON.parse(String(raw)) as { op?: unknown };
        if (typeof msg.op === "string" && guardedOps.has(msg.op)) ops.push(msg.op);
      } catch {
        // Ignore non-JSON frames.
      }
      server.send(raw);
    });
    server.onMessage((raw) => socket.send(raw));
  });
  return {
    ops,
    opened: () =>
      page.evaluate(() => JSON.parse(sessionStorage.getItem("__google_apps_opened") ?? "[]") as string[]),
  };
}

function seedConnections(app: Stage, workspaceId: string, rows: readonly SeedAccount[]) {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const now = Date.now();
    const insert = db.prepare(
      `INSERT INTO connections(
        id, workspace_id, connector, label, method, state, account, scopes, config,
        last_ok_at, created_at, updated_at, belongs_type, belongs_id, belongs_title, orphaned
      ) VALUES (?, ?, ?, ?, 'oauth', ?, ?, ?, '{}', ?, ?, ?, ?, ?, ?, ?)`,
    );
    for (const row of rows) {
      insert.run(
        row.id,
        workspaceId,
        row.connector,
        row.label,
        row.state,
        JSON.stringify({ id: row.email, name: row.label, email: row.email }),
        JSON.stringify(row.scopes),
        now,
        now,
        now,
        row.belongs?.type ?? null,
        row.belongs?.id ?? null,
        row.belongs?.title ?? null,
        row.orphaned ? 1 : 0,
      );
    }
  } finally {
    db.close();
  }
}

const visibleStatus = (row: Locator, label: string) =>
  row.getByText(label, { exact: true }).filter({ visible: true });

test("Settings > Google apps shows direct apps safely before sign-in and routes without starting setup", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Book club");
  const actions = await watchActions(page);

  await app.open(page, "/settings", ws);
  await page.getByRole("button", { name: "Work and apps", exact: true }).click();
  await page.getByRole("link", { name: "Google apps", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps$/);

  const section = page.getByRole("region", { name: "Google apps", exact: true });
  await expect(section).toContainText("Direct Google sign-ins in this workspace.");
  await expect(section).toContainText("This shows what Google allowed at sign-in, not a test of each app.");

  const list = section.getByRole("list", { name: "Google apps", exact: true });
  for (const name of ["Gmail", "Google Calendar", "Google Sheets"]) {
    const row = list.getByRole("listitem").filter({ hasText: name });
    await expect(visibleStatus(row, "Not connected")).toBeVisible();
  }

  await list.getByRole("button", { name: "Google Calendar", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps\?panel=connector(:|%3A)gcal$/);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByRole("heading", { name: "Google Calendar", exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Connect Google Calendar", exact: true })).toBeEnabled();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("Google client ID")).toHaveCount(0);

  await list.getByRole("button", { name: "Gmail", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps\?panel=connector(:|%3A)gmail$/);
  await expect(panel.getByRole("heading", { name: "Gmail", exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Connect Gmail", exact: true })).toBeEnabled();
  await expect(panel.getByRole("region", { name: "Gmail inbox sync" })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await section.getByRole("button", { name: "Open Connections", exact: true }).click();
  await expect(page).toHaveURL(/\/connections$/);
  await expect(page.getByRole("heading", { name: "Connect your apps", exact: true })).toBeVisible();

  expect(actions.ops).toEqual([]);
  expect(await actions.opened()).toEqual([]);
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});

test("Settings > Google apps groups per-account status and routes to each selected connection without running checks", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio accounts");
  const pending = (await app.call("connections.start", { connector: "sheets" }, ws)) as ConnectStep;
  await app.call(
    "mcp.add",
    { name: "Composio Connect", transport: { kind: "http", url: "https://connect.composio.dev/mcp" } },
    ws,
  );
  seedConnections(app, ws, [
    {
      id: `con_asha_gmail_${ws}`,
      connector: "gmail",
      label: "Asha",
      state: "ready",
      email: "asha@example.invalid",
      scopes: ["openid", auth + "userinfo.email"],
    },
    {
      id: `con_asha_gcal_${ws}`,
      connector: "gcal",
      label: "Asha",
      state: "ready",
      email: "asha@example.invalid",
      scopes: [auth + "calendar.events", auth + "calendar.readonly"],
    },
    {
      id: `con_asha_sheets_${ws}`,
      connector: "sheets",
      label: "Asha",
      state: "ready",
      email: "asha@example.invalid",
      scopes: [auth + "spreadsheets"],
      orphaned: true,
    },
    {
      id: `con_ravi_gcal_${ws}`,
      connector: "gcal",
      label: "Ravi",
      state: "ready",
      email: "ravi@example.invalid",
      scopes: [auth + "calendar.events"],
      belongs: { type: "customer", id: "cust_kiran", title: "Kiran Traders" },
    },
    {
      id: `con_ravi_sheets_${ws}`,
      connector: "sheets",
      label: "Ravi",
      state: "expired",
      email: "ravi@example.invalid",
      scopes: [auth + "spreadsheets"],
    },
    {
      id: `con_other_outlook_${ws}`,
      connector: "outlook",
      label: "Asha Outlook",
      state: "ready",
      email: "asha@example.invalid",
      scopes: [],
    },
    {
      id: `con_removed_gmail_${ws}`,
      connector: "gmail",
      label: "Gone",
      state: "removed",
      email: "gone@example.invalid",
      scopes: [auth + "gmail.modify"],
    },
  ]);

  const actions = await watchActions(page);
  await app.open(page, "/settings/google-apps", ws);

  const section = page.getByRole("region", { name: "Google apps", exact: true });

  const asha = section.getByRole("list", { name: "asha@example.invalid", exact: true });
  const ashaGmail = asha.getByRole("listitem").filter({ hasText: "Gmail" });
  await expect(visibleStatus(ashaGmail, "Permission not granted")).toBeVisible();
  await expect(ashaGmail).toContainText("Google did not allow reading and sending Gmail.");
  await expect(ashaGmail).not.toContainText("Permission granted");

  const ashaGcal = asha.getByRole("listitem").filter({ hasText: "Google Calendar" });
  await expect(visibleStatus(ashaGcal, "Permission granted")).toBeVisible();

  const ashaSheets = asha.getByRole("listitem").filter({ hasText: "Google Sheets" });
  await expect(visibleStatus(ashaSheets, "Not in use")).toBeVisible();
  await expect(ashaSheets).toContainText("Choose whose account this is before it can be used.");
  await expect(ashaSheets).not.toContainText("Permission granted");

  const ravi = section.getByRole("list", { name: "ravi@example.invalid", exact: true });
  await expect(
    visibleStatus(ravi.getByRole("listitem").filter({ hasText: "Gmail" }), "Not connected"),
  ).toBeVisible();

  const raviGcal = ravi.getByRole("listitem").filter({ hasText: "Google Calendar" });
  await expect(visibleStatus(raviGcal, "Partly allowed")).toBeVisible();
  await expect(raviGcal).toContainText("Used only for Kiran Traders.");
  await expect(raviGcal).toContainText("Google allowed only part of Calendar access.");

  const raviSheets = ravi.getByRole("listitem").filter({ hasText: "Google Sheets" });
  await expect(visibleStatus(raviSheets, "Expired")).toBeVisible();
  await expect(raviSheets).not.toContainText("Permission granted");

  const unfinished = section.getByRole("list", { name: "Unfinished sign-ins", exact: true });
  const pendingRow = unfinished.getByRole("listitem").filter({ hasText: "Google Sheets" });
  await expect(visibleStatus(pendingRow, "Setup incomplete")).toBeVisible();

  await expect(section).not.toContainText("gone@example.invalid");
  await expect(section).not.toContainText("Outlook");
  await expect(section).not.toContainText("Composio Connect");

  // Routing from Asha's Gmail row opens Gmail's connection panel with the matching status.
  await asha.getByRole("button", { name: "Gmail", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps\?panel=connector(:|%3A)gmail$/);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByRole("heading", { name: "Gmail", exact: true })).toBeVisible();
  const directAccounts = panel.getByRole("region", { name: "Direct accounts" });
  const panelAshaGmail = directAccounts.getByRole("listitem").filter({ hasText: "asha@example.invalid" });
  await expect(panelAshaGmail).toContainText("Permission not granted");
  await expect(panelAshaGmail).not.toContainText("Ready");
  await expect(panelAshaGmail).not.toContainText("Last worked");
  await expect(panelAshaGmail.getByRole("button", { name: "Sign in again", exact: true })).toBeVisible();
  await expect(panelAshaGmail.getByRole("button", { name: "Disconnect", exact: true })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // Routing from Ravi's Calendar row switches the panel to Google Calendar with both accounts.
  await ravi.getByRole("button", { name: "Google Calendar", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps\?panel=connector(:|%3A)gcal$/);
  await expect(panel.getByRole("heading", { name: "Google Calendar", exact: true })).toBeVisible();
  const panelAshaGcal = directAccounts.getByRole("listitem").filter({ hasText: "asha@example.invalid" });
  await expect(panelAshaGcal).toContainText("Ready");
  await expect(panelAshaGcal.getByRole("button", { name: "Sign in again" })).toHaveCount(0);
  const panelRaviGcal = directAccounts.getByRole("listitem").filter({ hasText: "ravi@example.invalid" });
  await expect(panelRaviGcal).toContainText("Partly allowed");
  await expect(panelRaviGcal).toContainText("Belongs to Kiran Traders");
  await expect(panelRaviGcal.getByRole("button", { name: "Sign in again", exact: true })).toBeVisible();

  // Routing from Unfinished sign-ins opens Google Sheets with the pending setup alongside existing accounts.
  await unfinished.getByRole("button", { name: "Google Sheets", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps\?panel=connector(:|%3A)sheets$/);
  await expect(panel.getByRole("heading", { name: "Google Sheets", exact: true })).toBeVisible();
  const panelAshaSheets = directAccounts.getByRole("listitem").filter({ hasText: "asha@example.invalid" });
  await expect(panelAshaSheets).toContainText("Its client was removed.");
  const panelRaviSheets = directAccounts.getByRole("listitem").filter({ hasText: "ravi@example.invalid" });
  await expect(panelRaviSheets).toContainText("Expired");
  await expect(panelRaviSheets.getByRole("button", { name: "Sign in again", exact: true })).toBeVisible();
  const panelPendingSheets = directAccounts.getByRole("listitem").filter({ hasText: "Setup incomplete" });
  await expect(panelPendingSheets.getByRole("button", { name: "Continue setup", exact: true })).toBeVisible();
  await expect(panelPendingSheets.getByRole("button", { name: "Cancel setup", exact: true })).toBeVisible();
  await expect(panelPendingSheets.getByRole("button", { name: "Check", exact: true })).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "Connect another account" })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // Viewing and routing across all Google apps triggers no external checks, sign-ins, or mutations.
  expect(actions.ops).toEqual([]);
  expect(await actions.opened()).toEqual([]);

  // Cancelling the local unfinished setup updates Settings > Google apps without touching other accounts.
  await panelPendingSheets.getByRole("button", { name: "Cancel setup", exact: true }).click();
  await expect(unfinished).toHaveCount(0);
  await expect(visibleStatus(raviSheets, "Expired")).toBeVisible();
  const remaining = (await app.call("connections.list", {}, ws)) as Connection[];
  expect(remaining.map((c) => c.id)).not.toContain(pending.connection_id);
  expect(remaining.map((c) => c.id)).toContain(`con_ravi_sheets_${ws}`);
  expect(actions.ops).toEqual(["connections.remove"]);
  expect(await actions.opened()).toEqual([]);
});

test("Settings > Google apps stays owner-only and routes safely in Hindi with an unfinished sign-in", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Lessons");
  const pending = (await app.call("connections.start", { connector: "gmail" }, ws)) as ConnectStep;

  const { code } = (await app.call("devices.pair_start", {
    name: "Fictional teammate device",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const paired = await page.request.post(app.url + "/api/pair", { data: { code } });
  expect(paired.ok()).toBe(true);
  const { ok } = (await paired.json()) as { ok: { token: string } };

  const memberContext = await browser.newContext();
  try {
    const memberPage = await memberContext.newPage();
    await memberPage.goto(app.url + "/settings/google-apps#token=" + ok.token);
    const search = memberPage.getByRole("searchbox", { name: "Search settings" });
    await expect(search).toBeVisible();
    await expect(memberPage.getByRole("link", { name: "Google apps" })).toHaveCount(0);
    await search.fill("Google apps");
    await expect(memberPage.getByText("No matching settings")).toBeVisible();
    await expect(memberPage.getByRole("region", { name: "Google apps" })).toHaveCount(0);
  } finally {
    await memberContext.close();
  }

  const actions = await watchActions(page);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/settings/google-apps", ws);

  const section = page.getByRole("region", { name: "Google ऐप", exact: true });
  const unfinished = section.getByRole("list", { name: "अधूरे साइन इन", exact: true });
  await expect(
    visibleStatus(unfinished.getByRole("listitem").filter({ hasText: "Gmail" }), "सेटअप अधूरा है"),
  ).toBeVisible();

  const unused = section.getByRole("list", { name: "Google ऐप", exact: true });
  await expect(unused.getByRole("listitem")).toHaveCount(2);
  for (const name of ["Google Calendar", "Google Sheets"]) {
    await expect(
      visibleStatus(unused.getByRole("listitem").filter({ hasText: name }), "नहीं जुड़ा"),
    ).toBeVisible();
  }

  await unfinished.getByRole("button", { name: "Gmail", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/google-apps\?panel=connector(:|%3A)gmail$/);
  const panel = page.getByRole("complementary", { name: "विवरण" });
  await expect(panel.getByRole("heading", { name: "Gmail", exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "सेटअप जारी रखें", exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "सेटअप रद्द करें", exact: true })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect(actions.ops).toEqual([]);
  expect(await actions.opened()).toEqual([]);
  const accounts = (await app.call("connections.list", {}, ws)) as Connection[];
  expect(accounts.map((c) => c.id)).toEqual([pending.connection_id]);
});
