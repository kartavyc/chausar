import { expect, test as base } from "@playwright/test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Input, OpName, Output } from "../../src/contracts";
import { standIn } from "./acp-program";
import { desktopComputers } from "./computers";
import { startEngine } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const desktop = "http://tauri.localhost";
const id = "hermes";
const model = "second:shared";

async function workshop(home: string) {
  mkdirSync(join(home, "bin"));
  writeFileSync(join(home, "bin", id), standIn(home), { mode: 0o700 });
  const app = await startEngine(0, {
    ui,
    env: { HOME: home, PATH: "/usr/bin:/bin", SHELL: "/bin/sh", CHAUSAR_KEY: "file" },
  });
  const call = <N extends OpName>(op: N, input: Input<N>, ws?: string) =>
    app.call(op, input, ws) as Promise<Output<N>>;
  const log = (file: string) => {
    const path = join(home, "hermes." + file);
    return existsSync(path) ? readFileSync(path, "utf8").trim().split("\n") : [];
  };
  const provider = async (ws: string) => (await call("providers.list", {}, ws)).find((p) => p.id === id)!;
  const expiresAt = Date.now() + 30 * 86_400_000;
  const signIn = (signedInAt: number) =>
    writeFileSync(join(home, "hermes.subscription"), JSON.stringify({ signedInAt, expiresAt }));
  const testConnection = async (ws: string) => {
    const warning = (await provider(ws)).before_connect!;
    await call("providers.connect", { id, agreed: true, reviewed_access: warning }, ws);
    await call("providers.test", { id, model }, ws);
    await call("providers.set_default", { id, model }, ws);
  };
  return { app, call, log, provider, signIn, testConnection };
}

const test = base.extend<{ studio: Awaited<ReturnType<typeof workshop>> }>({
  // oxlint-disable-next-line no-empty-pattern
  studio: async ({}, give) => {
    const home = mkdtempSync(join(tmpdir(), "chausar-studio-"));
    try {
      const studio = await workshop(home);
      try {
        await give(studio);
      } finally {
        studio.app.stop();
      }
    } finally {
      rmSync(home, { recursive: true, force: true });
    }
  },
});

test("Hindi desktop separates a personal program check from business access across reconnect", async ({
  page,
  studio,
}) => {
  const { app, call, log, provider } = studio;
  const { id: ws } = await call("workspaces.create", { name: "मीरा प्रिंट", kind: "business" });
  const { id: other } = await call("workspaces.create", { name: "आशा स्टूडियो", kind: "business" });
  await page.setViewportSize({ width: 390, height: 780 });
  await desktopComputers(page, app, ws, []);
  await page.goto(desktop);
  await page.getByRole("radio", { name: "हिन्दी" }).click();
  const overview = page.getByRole("region", { name: "Chausar किन कामों के लिए आपसे मंज़ूरी माँगता है" });
  await overview.locator("summary").press("Enter");
  await expect(overview.getByText(/कमांड चला सकता है और इंटरनेट इस्तेमाल कर सकता है/)).toBeVisible();
  await page.getByRole("button", { name: "AI के दूसरे विकल्प", exact: true }).click();
  const row = page.getByRole("listitem").filter({ has: page.getByText("Hermes", { exact: true }) });
  const check = row.getByRole("button", { name: "Hermes के मॉडल जाँचें" });
  const review = page.getByRole("dialog", { name: "Hermes जोड़ने से पहले" });
  const cancel = review.getByRole("button", { name: "रद्द करें" });
  const allow = row.getByRole("switch");
  const grant = page.getByRole("dialog").filter({ hasText: "मीरा प्रिंट" });
  const prompts = () => log("events").filter((e) => e === "work" || e === "test");
  const picker = page.getByRole("dialog", { name: "Hermes से मॉडल चुनें" });
  const testModel = async () => {
    await picker.getByRole("button", { name: "परखें", exact: true }).click();
    await expect(picker.getByRole("button", { name: "पहुँच की समीक्षा करें" })).toBeVisible();
    await picker.getByRole("button", { name: "रद्द करें", exact: true }).click();
  };
  const connect = async () => {
    await check.press("Enter");
    await expect(review).toContainText("आपसे पहले पूछे बिना");
    await expect(review).toContainText("खाली सत्र");
    await expect(review).toContainText("फ़ाइलों की पहुँच");
    await expect(cancel).toBeFocused();
    expect(await review.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await review.getByRole("button", { name: "ठीक है, जोड़ें" }).click();
    // In Settings a newly connected row moves to a different list.
    const choose = row.getByRole("button", { name: /मॉडल चुनें/ });
    await expect(picker.or(choose).first()).toBeVisible();
    if (!(await picker.isVisible())) await choose.click();
    await picker.getByRole("radio", { name: model }).check();
    await expect(picker).toContainText("इसका शुल्क लग सकता है");
  };
  await check.press("Enter");
  await expect(cancel).toBeFocused();
  await cancel.press("Escape");
  await expect(review).toHaveCount(0);
  await call("providers.detect", { id }, ws);
  const initial = await provider(ws);
  expect(initial.connected).toBe(false);
  // Even a submitted yes must cover the current disclosure about existing sign-ins.
  const oldWarning = initial.before_connect!.replace(" with your existing settings and sign-ins", "");
  expect(oldWarning).not.toBe(initial.before_connect);
  await expect(
    call("providers.connect", { id, agreed: true, reviewed_access: oldWarning }, ws),
  ).rejects.toThrow(initial.before_connect!);
  expect(log("starts")).toEqual([]);

  studio.signIn(Date.now() - 86_400_000);
  await connect();
  expect(log("starts").length).toBeGreaterThan(0);
  expect(log("events")).toContain("auth/status");
  expect(prompts()).toEqual([]);
  await testModel();
  await expect(picker).toBeHidden();
  await expect(allow).not.toBeChecked();
  expect(prompts()).toEqual(["test"]);
  const tested = await provider(ws);
  expect(tested).toMatchObject({ connected: true, state: "ready", works_here: false });
  const reviewForMeera = { id, allowed: true, reviewed: tested.work_revision! };
  expect(reviewForMeera.reviewed).toBeTruthy();
  await expect(call("providers.allow_work", reviewForMeera, other)).rejects.toThrow("The program changed");
  // A fresh login with the same expiry must close an open business review.
  await allow.click();
  await expect(grant).toBeVisible();
  studio.signIn(Date.now() - 60_000);
  await call("providers.detect", { id }, ws);
  await expect(grant).toHaveCount(0);
  const changed = await provider(ws);
  expect(changed.works_here).toBe(false);
  expect(changed.continuity?.revision).not.toBe(tested.continuity?.revision);
  const queue = async (workspace: string) => {
    const lead = (await call("agents.list", {}, workspace)).find((a) => a.lead)!;
    const chat = await call("conversations.create", { agent_ids: [lead.id] }, workspace);
    await call("messages.send", { conversation_id: chat.id, text: "Draft a sample price list." }, workspace);
    return async () => (await call("runs.list", { conversation_id: chat.id }, workspace))[0]?.state;
  };
  const here = await queue(ws);
  const there = await queue(other);
  await expect.poll(here).toBe("waiting");
  await expect.poll(there).toBe("waiting");
  await allow.click();
  await expect(grant).toContainText("रुका हुआ काम तुरंत फिर शुरू हो सकता है");
  await page.keyboard.press("Escape");
  await expect(grant).toHaveCount(0);
  expect((await provider(ws)).works_here).toBe(false);
  expect(prompts()).toEqual(["test"]);
  await allow.click();
  await grant.getByRole("button", { name: "इस कारोबार के लिए अनुमति दें" }).click();
  await expect.poll(async () => (await provider(ws)).works_here).toBe(true);
  expect((await provider(other)).works_here).toBe(false);
  await expect.poll(here).toBe("done");
  expect(await there()).toBe("waiting");
  expect(prompts()).toEqual(["test", "work"]);
  await page.goto(desktop + "/settings/ai?provider=hermes");
  await expect(allow).toBeChecked();
  await row.getByRole("button", { name: "Hermes के लिए और" }).click();
  await page.getByRole("menuitem", { name: "इस्तेमाल बंद करें" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "इस्तेमाल बंद करें" }).click();
  await expect(check).toBeVisible();
  expect(await provider(ws)).toMatchObject({ connected: false, works_here: false });
  const starts = log("starts");
  await app.kill();
  await app.restart();
  await page.reload();
  await call("providers.detect", { id }, ws);
  await check.click();
  await cancel.click();
  expect(log("starts")).toEqual(starts);
  await connect();
  expect(prompts()).toEqual(["test", "work"]);
  await testModel();
  await expect(picker).toBeHidden();
  await expect(allow).not.toBeChecked();
  await expect(call("providers.allow_work", reviewForMeera, ws)).rejects.toThrow("The program changed");
  expect(await provider(ws)).toMatchObject({ connected: true, state: "ready", works_here: false });
  expect(await there()).toBe("waiting");
  expect(prompts()).toEqual(["test", "work", "test"]);
});

test("a changed Hermes sign-in rejects an in-flight business grant", async ({ studio }) => {
  const { call, provider, signIn } = studio;
  const { id: ws } = await call("workspaces.create", { name: "Meera Print", kind: "business" });
  signIn(Date.now() - 86_400_000);
  await studio.testConnection(ws);
  const before = await provider(ws);
  expect(before).toMatchObject({ state: "ready", works_here: false });
  expect(before.work_revision).toBeTruthy();

  // The owner already clicked. The status check finishes before the grant reaches the engine.
  signIn(Date.now() - 60_000);
  await call("providers.detect", { id }, ws);
  const current = await provider(ws);
  expect(current.continuity?.revision).not.toBe(before.continuity?.revision);
  expect(current.work_revision).not.toBe(before.work_revision);
  await call("providers.detect", { id }, ws);
  expect((await provider(ws)).work_revision).toBe(current.work_revision);
  const grant = (reviewed: string) => call("providers.allow_work", { id, allowed: true, reviewed }, ws);
  await expect(grant(before.work_revision!)).rejects.toThrow("The program changed");
  expect((await provider(ws)).works_here).toBe(false);
  await expect(grant(current.work_revision!)).resolves.toMatchObject({ works_here: true });
});

test("raising agent access leaves a personal program request pending and lowering it withdraws the request", async ({
  page,
  studio,
}) => {
  const { app, call, log, provider } = studio;
  const { id: ws } = await call("workspaces.create", { name: "Meera Print", kind: "business" });
  await studio.testConnection(ws);
  await call(
    "providers.allow_work",
    { id, allowed: true, reviewed: (await provider(ws)).work_revision! },
    ws,
  );
  const agent = await call("agents.create", { name: "Ira", autonomy: "prepare", provider_id: id, model }, ws);
  const chat = await call("conversations.create", { agent_ids: [agent.id] }, ws);
  await desktopComputers(page, app, ws, []);
  await page.goto(desktop + "/chat/" + chat.id);
  const box = page.getByRole("textbox", { name: "Message Ira", exact: true });
  await box.fill("Please run make for the menu.");
  await box.press("Enter");
  const card = page.getByRole("article", { name: /make menu/ });
  const once = card.getByRole("button", { name: "Allow once" });
  await expect(once).toBeEnabled();
  const [request] = await call("approvals.list", { state: "pending" }, ws);
  expect(request).toMatchObject({ tool: "runs.own_tool", native_permission_delivery: "waiting" });
  const approval = () => call("approvals.get", { id: request!.id }, ws);
  const level = async () => (await call("agents.get", { id: agent.id }, ws)).autonomy;
  const settings = await page.context().newPage();
  await settings.goto(desktop + "/agents/" + agent.id + "?tab=may");
  const raise = settings.getByRole("radio", { name: /^Runs it alone/ });
  await raise.click();
  const consent = settings.getByRole("dialog", { name: "Let Ira do more?" });
  await expect(consent.getByText("Sending messages, without asking you")).toBeVisible();
  expect(await level()).toBe("prepare");
  await consent.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(level).toBe("autonomous");
  expect(await approval()).toMatchObject({ state: "pending", native_permission_delivery: "waiting" });
  await expect(once).toBeEnabled();
  expect(log("answer")).toEqual([]);
  await settings.getByRole("radio", { name: /^Only suggests/ }).click();
  await expect.poll(level).toBe("suggest");
  await expect.poll(approval).toMatchObject({ state: "withdrawn" });
  await expect(card.getByText("Permission request cancelled")).toBeVisible();
  await expect(once).toHaveCount(0);
  const [run] = await call("runs.list", { conversation_id: chat.id }, ws);
  expect(run).toMatchObject({ state: "failed", error: { code: "uncertain" } });
  expect(log("answer")).not.toContain("yes");
});
