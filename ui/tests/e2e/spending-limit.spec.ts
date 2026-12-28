import { DatabaseSync } from "node:sqlite";
import type { Locator, Page } from "@playwright/test";
import type { Input, Output, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

type View = Output<"permissions.spending_limit">;
type Write = Input<"permissions.set_spending_limit">;

test.use({ trace: "off" });

const section = (page: Page) => page.getByRole("region", { name: "Spending limit", exact: true });
const read = (app: Stage, ws: string) => app.call("permissions.spending_limit", {}, ws) as Promise<View>;

async function openDesktop(app: Stage, page: Page, workspace: string, token = app.token) {
  await page.addInitScript(
    ({ url, token, workspace }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      sessionStorage.setItem(`chausar.window-workspace.${new URL(url).host}`, workspace);
    },
    { url: app.url, token, workspace },
  );
  if (token === app.token) await app.open(page, "/permissions", workspace);
  else await page.goto(app.url + "/permissions#token=" + token);
}

async function choose(page: Page, dialog: Locator, label: string, value: string) {
  await dialog.getByRole("combobox", { name: label }).click();
  await page.getByRole("option", { name: value, exact: true }).click();
}

function seedSpending(app: Stage, studio: string, shop: string) {
  const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const receipt = db.prepare(`INSERT INTO receipts
      (id, workspace_id, tool, key, summary, request, state, attempts, created_at, updated_at)
      VALUES (?, ?, 'browser.pay', ?, 'Fictional checkout record', '{}', ?, 1, ?, ?)`);
    const payment = db.prepare(
      "INSERT INTO account_payments(receipt_id, at, currency, minor) VALUES (?, ?, 'KWD', ?)",
    );
    const now = Date.now();
    receipt.run("rcp_paper_confirmed", studio, "paper-confirmed", "confirmed", now, now);
    receipt.run("rcp_paper_uncertain", shop, "paper-uncertain", "uncertain", now, now);
    payment.run("rcp_paper_confirmed", now, 1_125);
    payment.run("rcp_paper_uncertain", now, 2_002);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

test("desktop reviews exact shared spending amounts and guards both edits and clearing against stale reviews", async ({
  fresh,
  page,
  context,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const studio = await fresh.workspace("Fictional paper studio");
  const shop = await fresh.workspace("Fictional stationery shop");
  seedSpending(fresh, studio, shop);
  const writes: Write[] = [];
  let holdSettings = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(raw.toString()) as { op?: string; input: Write };
      if (frame.op === "permissions.set_spending_limit") writes.push(frame.input);
      engine.send(raw);
    });
    engine.onMessage((raw) => {
      const frame = JSON.parse(raw.toString()) as { event?: { topic: string } };
      if (!holdSettings || frame.event?.topic !== "settings") socket.send(raw);
    });
  });
  const second = await context.newPage();
  await openDesktop(fresh, page, studio);
  await openDesktop(fresh, second, shop);
  await expect(section(second).getByText("No spending limit set")).toBeVisible();
  await section(page).getByRole("button", { name: "Set spending limit" }).click();
  const create = page.getByRole("dialog", { name: "Set spending limit" });
  const createAmount = create.getByRole("textbox", { name: "Amount" });
  const zone = create.getByRole("textbox", { name: "Time zone" });
  const createSave = create.getByRole("button", { name: "Save spending limit" });
  await choose(page, create, "Currency", "KWD");
  await choose(page, create, "When it resets", "Every week");
  await createAmount.fill("10.001");
  await zone.fill("+03:00");
  await expect(createSave).toBeDisabled();
  await zone.fill("Asia/Kuwait");
  await createAmount.press("Enter");
  await expect(createSave).toBeEnabled();
  expect(writes).toEqual([]);
  expect((await read(fresh, studio)).limit).toBeNull();

  await createSave.click();
  await expect(section(second).getByText("Every week · Asia/Kuwait")).toBeVisible();
  const saved = await read(fresh, studio);
  expect(saved).toMatchObject({
    workspace_id: studio,
    limit: { amount: { minor: 10_001, currency: "KWD" }, period: "week", timezone: "Asia/Kuwait" },
    spent: { minor: 1_125, currency: "KWD" },
    reserved: { minor: 2_002, currency: "KWD" },
    remaining: { minor: 6_874, currency: "KWD" },
  });
  for (const [label, amount] of [
    ["Spent", /KWD\s1\.125/],
    ["Pending", /KWD\s2\.002/],
    ["Available", /KWD\s6\.874/],
  ] as const) {
    await expect(section(second).locator("dl > div").filter({ hasText: label })).toContainText(amount);
  }

  const changeFromShop = async (minor: number) => {
    const current = await read(fresh, shop);
    if (!current.limit) throw new Error("Expected a saved spending limit in the other workspace");
    const input: Write = {
      workspace_id: shop,
      revision: current.revision,
      limit: { ...current.limit, amount: { minor, currency: "KWD" } },
    };
    await fresh.call("permissions.set_spending_limit", input, shop);
  };
  await section(page).getByRole("button", { name: "Edit spending limit" }).click();
  const edit = page.getByRole("dialog", { name: "Edit spending limit" });
  const editAmount = edit.getByRole("textbox", { name: "Amount" });
  const editSave = edit.getByRole("button", { name: "Save spending limit" });
  await expect(editAmount).toHaveValue("10.001");
  await choose(page, edit, "Currency", "JPY");
  await editAmount.fill("640.1");
  await expect(editSave).toBeDisabled();
  await editAmount.fill("640");
  await expect(editSave).toBeEnabled();
  await changeFromShop(12_345);
  await expect(edit.getByRole("alert")).toContainText("The spending limit changed.");
  await expect(editAmount).toHaveValue("640");
  await expect(editSave).toBeDisabled();
  await edit.getByRole("button", { name: "Cancel" }).click();
  expect(writes).toHaveLength(1);

  await section(page).getByRole("button", { name: "Edit spending limit" }).click();
  await choose(page, edit, "Currency", "JPY");
  await editAmount.fill("640");
  await editSave.click();
  await expect(
    section(second)
      .getByRole("paragraph")
      .filter({ hasText: /JPY\s640/ }),
  ).toBeVisible();
  expect((await read(fresh, studio)).limit?.amount).toEqual({ minor: 640, currency: "JPY" });

  const clear = page.getByRole("dialog", { name: "Clear spending limit?" });
  const openClear = () => section(page).getByRole("button", { name: "Clear spending limit" }).click();
  const confirm = clear.getByRole("button", { name: "Clear spending limit" });
  await openClear();
  await expect(clear.getByRole("button", { name: "Cancel" })).toBeFocused();
  await clear.getByRole("button", { name: "Cancel" }).click();
  expect(writes).toHaveLength(2);
  const reviewed = await read(fresh, studio);
  await openClear();
  await expect(confirm).toBeEnabled();
  holdSettings = true;
  await changeFromShop(13_500);
  await confirm.click();
  await expect(clear.getByRole("alert")).toContainText("The spending limit changed.");
  await expect(confirm).toBeDisabled();
  expect(writes[2]).toEqual({ workspace_id: studio, revision: reviewed.revision, limit: null });
  expect((await read(fresh, studio)).limit?.amount.minor).toBe(13_500);

  holdSettings = false;
  await clear.getByRole("button", { name: "Cancel" }).click();
  await expect(section(page).getByText(/KWD\s13\.500/)).toBeVisible();
  await openClear();
  await confirm.click();
  await expect(section(page).getByText("No spending limit set")).toBeVisible();
  await expect(section(second).getByText("No spending limit set")).toBeVisible();
  await expect(section(page).getByRole("heading", { name: "Spending limit" })).toBeVisible();
  expect(await read(fresh, shop)).toMatchObject({
    limit: null,
    spent: null,
    reserved: null,
    remaining: null,
  });
  expect(writes).toHaveLength(4);
});

test("desktop shows Hindi controls only to the host owner", async ({ fresh, page, browser }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("Fictional paper counter");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await openDesktop(fresh, page, ws);
  const region = page.getByRole("region", { name: "खर्च की सीमा", exact: true });
  await region.getByRole("button", { name: "खर्च की सीमा तय करें" }).click();
  const dialog = page.getByRole("dialog", { name: "खर्च की सीमा तय करें" });
  await expect(dialog.getByRole("textbox", { name: "रकम" })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "खर्च की सीमा सहेजें" })).toBeDisabled();

  const { code } = (await fresh.call(
    "devices.pair_start",
    {
      role: "owner",
      name: "Fictional paired paper tablet",
      workspaces: [ws],
    },
    ws,
  )) as Pairing;
  const response = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string } };
  const peer = await browser.newPage();
  try {
    await openDesktop(fresh, peer, ws, ok.token);
    await expect(peer.getByRole("heading", { name: "Permissions", exact: true })).toBeVisible();
    await expect(section(peer)).toHaveCount(0);
    const peerCall = caller(fresh.url, ok.token);
    const identity = (await peerCall("people.me", {}, ws)) as { role: string; host_owner?: boolean };
    expect(identity.role).toBe("owner");
    expect(identity.host_owner ?? false).toBe(false);
    await expect(peerCall("permissions.spending_limit", {}, ws)).rejects.toThrow();
    const { revision } = await read(fresh, ws);
    await expect(
      peerCall("permissions.set_spending_limit", { workspace_id: ws, revision, limit: null }, ws),
    ).rejects.toThrow();
  } finally {
    await peer.close();
  }
});
