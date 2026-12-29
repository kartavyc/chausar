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

async function expectSummary(
  page: Page,
  expected: { limit: RegExp; period: string; spent: RegExp; pending: RegExp; available: RegExp },
) {
  const region = section(page);
  await expect(region.locator("p.nums")).toContainText(expected.limit);
  await expect(region.getByText(expected.period, { exact: true })).toBeVisible();
  for (const [label, amount] of [
    ["Spent", expected.spent],
    ["Pending", expected.pending],
    ["Available", expected.available],
  ] as const) {
    await expect(region.locator("dl > div").filter({ hasText: label })).toContainText(amount);
  }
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
    receipt.run("rcp_bindery_confirmed", studio, "bindery-confirmed", "confirmed", now, now);
    receipt.run("rcp_shop_uncertain", shop, "shop-uncertain", "uncertain", now, now);
    payment.run("rcp_bindery_confirmed", now, 1_125);
    payment.run("rcp_shop_uncertain", now, 2_002);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

async function setLimit(app: Stage, ws: string, limit: Write["limit"]) {
  const current = await read(app, ws);
  const input: Write = { workspace_id: ws, revision: current.revision, limit };
  return (await app.call("permissions.set_spending_limit", input, ws)) as View;
}

test("two simultaneous reviews across workspaces stay guarded while period changes and receipt settlement refresh totals", async ({
  fresh,
  page,
  context,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const studio = await fresh.workspace("Fictional bindery studio");
  const shop = await fresh.workspace("Fictional bookshop counter");
  seedSpending(fresh, studio, shop);
  await setLimit(fresh, studio, {
    amount: { minor: 10_001, currency: "KWD" },
    period: "week",
    timezone: "Asia/Kuwait",
  });

  const second = await context.newPage();
  try {
    await openDesktop(fresh, page, studio);
    await openDesktop(fresh, second, shop);
    const initial = {
      limit: /KWD\s10\.001/,
      period: "Every week · Asia/Kuwait",
      spent: /KWD\s1\.125/,
      pending: /KWD\s2\.002/,
      available: /KWD\s6\.874/,
    };
    await expectSummary(page, initial);
    await expectSummary(second, initial);

    // Both workspaces open an edit review simultaneously; the second switches to "Never resets".
    await section(page).getByRole("button", { name: "Edit spending limit" }).click();
    await section(second).getByRole("button", { name: "Edit spending limit" }).click();
    const studioEdit = page.getByRole("dialog", { name: "Edit spending limit" });
    const shopEdit = second.getByRole("dialog", { name: "Edit spending limit" });
    const studioAmount = studioEdit.getByRole("textbox", { name: "Amount" });
    const studioSave = studioEdit.getByRole("button", { name: "Save spending limit" });
    await studioAmount.fill("9.500");

    await choose(second, shopEdit, "When it resets", "Never resets");
    await expect(
      shopEdit.getByText("A limit that never resets counts spending from when it is enabled."),
    ).toBeVisible();
    await shopEdit.getByRole("textbox", { name: "Amount" }).fill("15.000");
    await shopEdit.getByRole("button", { name: "Save spending limit" }).click();
    await expect(shopEdit).toHaveCount(0);

    const neverResets = {
      limit: /KWD\s15\.000/,
      period: "Never resets · Asia/Kuwait",
      spent: /KWD\s0\.000/,
      pending: /KWD\s0\.000/,
      available: /KWD\s15\.000/,
    };
    await expectSummary(second, neverResets);
    await expect(studioEdit.getByRole("alert")).toContainText("The spending limit changed.");
    await expect(studioAmount).toHaveValue("9.500");
    await expect(studioSave).toBeDisabled();

    await studioEdit.getByRole("button", { name: "Cancel" }).click();
    await expect(studioEdit).toHaveCount(0);
    await expectSummary(page, neverResets);
    expect(await read(fresh, studio)).toMatchObject({
      workspace_id: studio,
      limit: { amount: { minor: 15_000, currency: "KWD" }, period: "none", timezone: "Asia/Kuwait" },
      spent: { minor: 0, currency: "KWD" },
      reserved: { minor: 0, currency: "KWD" },
      remaining: { minor: 15_000, currency: "KWD" },
    });

    // Returning to a calendar period brings prior period records back; settling the uncertain
    // payment in shop releases its pending hold and refreshes totals live in studio as well.
    await section(second).getByRole("button", { name: "Edit spending limit" }).click();
    await choose(second, shopEdit, "When it resets", "Every month");
    await shopEdit.getByRole("textbox", { name: "Amount" }).fill("8.000");
    await shopEdit.getByRole("button", { name: "Save spending limit" }).click();
    await expect(shopEdit).toHaveCount(0);

    const monthlyBeforeSettle = {
      limit: /KWD\s8\.000/,
      period: "Every month · Asia/Kuwait",
      spent: /KWD\s1\.125/,
      pending: /KWD\s2\.002/,
      available: /KWD\s4\.873/,
    };
    await expectSummary(second, monthlyBeforeSettle);
    await expectSummary(page, monthlyBeforeSettle);

    await fresh.call(
      "receipts.settle",
      { id: "rcp_shop_uncertain", attempt: 1, happened: false, note: "Fictional shop confirmed no charge" },
      shop,
    );
    const monthlyAfterSettle = {
      limit: /KWD\s8\.000/,
      period: "Every month · Asia/Kuwait",
      spent: /KWD\s1\.125/,
      pending: /KWD\s0\.000/,
      available: /KWD\s6\.875/,
    };
    await expectSummary(second, monthlyAfterSettle);
    await expectSummary(page, monthlyAfterSettle);
    expect(await read(fresh, studio)).toMatchObject({
      spent: { minor: 1_125, currency: "KWD" },
      reserved: { minor: 0, currency: "KWD" },
      remaining: { minor: 6_875, currency: "KWD" },
    });

    // Simultaneous edit in studio and clear in shop: clearing blocks the open edit dialog.
    await section(page).getByRole("button", { name: "Edit spending limit" }).click();
    await studioAmount.fill("20.000");
    await section(second).getByRole("button", { name: "Clear spending limit" }).click();
    const shopClear = second.getByRole("dialog", { name: "Clear spending limit?" });
    await shopClear.getByRole("button", { name: "Clear spending limit" }).click();
    await expect(shopClear).toHaveCount(0);
    await expect(section(second).getByText("No spending limit set")).toBeVisible();

    await expect(studioEdit.getByRole("alert")).toContainText("The spending limit changed.");
    await expect(studioAmount).toHaveValue("20.000");
    await expect(studioSave).toBeDisabled();
    await studioEdit.getByRole("button", { name: "Cancel" }).click();
    await expect(section(page).getByText("No spending limit set")).toBeVisible();
    expect(await read(fresh, studio)).toMatchObject({
      limit: null,
      spent: null,
      reserved: null,
      remaining: null,
    });
    await section(page).getByRole("link", { name: "Review media limits" }).click();
    const costs = page.getByRole("region", { name: "Generation costs" });
    await costs.getByRole("button", { name: "Edit limit" }).click();
    await expect(page.getByRole("dialog", { name: "Limit paid generations" })).toBeVisible();
  } finally {
    await second.close();
  }
});

test("revoking a paired owner and archiving a workspace invalidate open spending access and reviews", async ({
  fresh,
  page,
  context,
  browser,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const studio = await fresh.workspace("Fictional ink studio");
  const shop = await fresh.workspace("Fictional print counter");
  await setLimit(fresh, studio, {
    amount: { minor: 12_000, currency: "KWD" },
    period: "week",
    timezone: "Asia/Kuwait",
  });

  const { code } = (await fresh.call(
    "devices.pair_start",
    { role: "owner", name: "Fictional paired ink tablet", workspaces: [studio, shop] },
    studio,
  )) as Pairing;
  const response = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBe(true);
  const { ok: paired } = (await response.json()) as { ok: { device_id: string; token: string } };
  const peerCall = caller(fresh.url, paired.token);

  const peer = await browser.newPage();
  const second = await context.newPage();
  try {
    await openDesktop(fresh, peer, studio, paired.token);
    await expect(peer.getByRole("heading", { name: "Permissions", exact: true })).toBeVisible();
    await expect(section(peer)).toHaveCount(0);

    const revoked = await fresh.call("devices.revoke", { id: paired.device_id });
    expect(revoked).toMatchObject({ ok: true });
    await expect(peer.getByRole("heading", { name: /does not know this device/ })).toBeVisible();
    await expect(peer.getByRole("heading", { name: "Permissions", exact: true })).toHaveCount(0);
    await expect(peerCall("people.me", {}, studio)).rejects.toThrow();
    await expect(peerCall("permissions.spending_limit", {}, studio)).rejects.toThrow();
    const activeView = await read(fresh, studio);
    await expect(
      peerCall(
        "permissions.set_spending_limit",
        { workspace_id: studio, revision: activeView.revision, limit: null },
        studio,
      ),
    ).rejects.toThrow();

    // Archiving a workspace closes an open spending-limit review there and refuses stale writes.
    await openDesktop(fresh, page, studio);
    await openDesktop(fresh, second, shop);
    await expect(section(page).locator("p.nums")).toContainText(/KWD\s12\.000/);
    await expect(section(second).locator("p.nums")).toContainText(/KWD\s12\.000/);

    const beforeArchive = await read(fresh, studio);
    await section(page).getByRole("button", { name: "Edit spending limit" }).click();
    const studioEdit = page.getByRole("dialog", { name: "Edit spending limit" });
    await studioEdit.getByRole("textbox", { name: "Amount" }).fill("25.000");

    await fresh.call("workspaces.archive", { id: studio });
    await expect(studioEdit).toHaveCount(0);
    await expect(section(page).locator("p.nums")).toContainText(/KWD\s12\.000/);
    await expect(read(fresh, studio)).rejects.toThrow();
    await expect(
      fresh.call(
        "permissions.set_spending_limit",
        {
          workspace_id: studio,
          revision: beforeArchive.revision,
          limit: { amount: { minor: 25_000, currency: "KWD" }, period: "week", timezone: "Asia/Kuwait" },
        },
        studio,
      ),
    ).rejects.toThrow();
    expect((await read(fresh, shop)).limit?.amount.minor).toBe(12_000);

    // An active workspace can still change the limit and both open windows receive fresh totals.
    await section(second).getByRole("button", { name: "Edit spending limit" }).click();
    const shopEdit = second.getByRole("dialog", { name: "Edit spending limit" });
    await shopEdit.getByRole("textbox", { name: "Amount" }).fill("14.000");
    await shopEdit.getByRole("button", { name: "Save spending limit" }).click();
    await expect(shopEdit).toHaveCount(0);
    const updated = {
      limit: /KWD\s14\.000/,
      period: "Every week · Asia/Kuwait",
      spent: /KWD\s0\.000/,
      pending: /KWD\s0\.000/,
      available: /KWD\s14\.000/,
    };
    await expectSummary(second, updated);
    await expectSummary(page, updated);
    expect((await read(fresh, shop)).limit?.amount).toEqual({ minor: 14_000, currency: "KWD" });
  } finally {
    await peer.close();
    await second.close();
  }
});
