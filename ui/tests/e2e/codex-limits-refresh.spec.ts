/**
 * RZ-174: a synthetic Codex account owner refreshes plan limits from the local fake app-server
 * and sees updated usage percentages and reset times in the UI without triggering model calls.
 */
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { Provider } from "../../src/contracts";
import { startEngine } from "./engine";
import { testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;

type RateLimitWindow = {
  usedPercent: number;
  windowDurationMins: number;
  resetsAt: number;
};

type RateLimitsPayload = {
  email?: string;
  problem?: "stopped" | "expired";
  rateLimits: {
    credits?: { hasCredits: boolean; unlimited: boolean };
    primary?: RateLimitWindow;
    secondary?: RateLimitWindow | null;
  };
};

/** Synthetic `codex app-server` reading its limits payload from disk and logging JSON-RPC methods. */
const codexStandIn = (limitsFile: string, methodsFile: string, homeFile: string) =>
  `#!${process.execPath}
const fs = require("fs");
fs.writeFileSync(${JSON.stringify(homeFile)}, process.env.CODEX_HOME || "");
const say = (m) => process.stdout.write(JSON.stringify(m) + "\\n");
let buf = "";
process.stdin.on("data", (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf("\\n")) >= 0) {
    const line = buf.slice(0, i);
    buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    const m = JSON.parse(line);
    if (m.method) {
      fs.appendFileSync(${JSON.stringify(methodsFile)}, m.method + "\\n");
    }
    if (m.id === undefined) continue;
    const ok = (result) => say({ id: m.id, result });
    if (m.method === "initialize") {
      ok({ userAgent: "chausar/0.178.0 (Mac OS)" });
    } else if (m.method === "config/read") {
      ok({ config: { cli_auth_credentials_store: "file" } });
    } else if (m.method === "account/read") {
      ok({
        account: { type: "chatgpt", email: JSON.parse(fs.readFileSync(${JSON.stringify(limitsFile)}, "utf8")).email ?? "asha@example.com", planType: "plus" },
        requiresOpenaiAuth: true,
      });
    } else if (m.method === "account/rateLimits/read") {
      const payload = JSON.parse(fs.readFileSync(${JSON.stringify(limitsFile)}, "utf8"));
      if (payload.problem === "stopped") process.exit(1);
      if (payload.problem === "expired") say({id:m.id, error:{code:401,message:"authentication required"}});
      else ok(payload);
    } else if (m.method === "model/list") {
      ok({
        data: [
          {
            id: "m1",
            model: "m1",
            displayName: "M1",
            isDefault: true,
            hidden: false,
            supportedReasoningEfforts: [],
            defaultReasoningEffort: "medium",
            inputModalities: ["text"],
          },
        ],
        nextCursor: null,
      });
    } else if (m.method === "thread/start") {
      ok({ thread: { id: "t1" }, model: "m1", activePermissionProfile: { id: "chausar" } });
    } else if (m.method === "turn/start") {
      ok({ turn: { id: "u1", status: "inProgress" } });
      const note = (method, params) => say({ method, params: { threadId: "t1", turnId: "u1", ...params } });
      note("item/agentMessage/delta", { itemId: "i1", delta: "ready" });
      note("item/completed", { item: { type: "agentMessage", id: "i1", text: "ready", phase: null } });
      note("turn/completed", { turn: { id: "u1", status: "completed", error: null } });
    } else if (m.method === "thread/unsubscribe") {
      ok({ status: "unsubscribed" });
    } else {
      ok({});
    }
  }
});
process.stdin.on("end", () => process.exit(0));
`;

test("Codex owner refreshes plan limits from the local program without making model calls", async ({
  page,
}, info) => {
  test.setTimeout(60_000);
  const bare = mkdtempSync(join(tmpdir(), "chausar-codex-limits-"));
  const bin = join(bare, "bin");
  const log = join(bare, "log");
  mkdirSync(bin);
  mkdirSync(log);

  const limitsFile = join(log, "codex.limits.json");
  const methodsFile = join(log, "codex.methods");
  const homeFile = join(log, "codex.home");

  const writeLimits = (payload: RateLimitsPayload) => {
    const tmp = `${limitsFile}.tmp`;
    writeFileSync(tmp, JSON.stringify(payload));
    renameSync(tmp, limitsFile);
  };
  const countMethod = (method: string) =>
    existsSync(methodsFile)
      ? readFileSync(methodsFile, "utf8")
          .split("\n")
          .filter((line) => line === method).length
      : 0;

  const nowSec = Math.floor(Date.now() / 1000);
  const firstPrimaryResetSec = nowSec + 2 * 3600;
  const passedWeeklyResetSec = nowSec - 600;
  const nextPrimaryResetSec = firstPrimaryResetSec + 2 * 3600 + 25 * 60;
  const nextWeeklyResetSec = nowSec + 5 * 86_400;

  writeLimits({
    rateLimits: {
      primary: { usedPercent: 24, windowDurationMins: 300, resetsAt: firstPrimaryResetSec },
      secondary: { usedPercent: 88, windowDurationMins: 10_080, resetsAt: passedWeeklyResetSec },
    },
  });

  const fakeCodex = join(bin, "codex");
  writeFileSync(fakeCodex, codexStandIn(limitsFile, methodsFile, homeFile));
  chmodSync(fakeCodex, 0o755);

  const app = await startEngine(testPort(60 + info.workerIndex), {
    ui,
    env: {
      HOME: bare,
      PATH: `${bin}:/usr/bin:/bin`,
      SHELL: "/bin/sh",
      CODEX_HOME: join(bare, "codex"),
    },
  }).catch((error) => {
    rmSync(bare, { recursive: true, force: true });
    throw error;
  });

  try {
    const ws = (
      (await app.call("workspaces.create", { name: "Kaveri Dental Studio", kind: "business" })) as {
        id: string;
      }
    ).id;
    await app.call("workspaces.update", { id: ws, timezone: "America/New_York" }, ws);
    const getCodex = async () => {
      const list = (await app.call("providers.list", {}, ws)) as Provider[];
      const codex = list.find((provider) => provider.id === "codex");
      if (!codex) throw new Error("Codex provider missing from providers.list");
      return codex;
    };

    await app.call("providers.connect", { id: "codex" }, ws);
    await expect.poll(async () => (await getCodex()).state, { timeout: 30_000 }).toBe("ready");

    const codexHome = readFileSync(homeFile, "utf8");
    expect(codexHome.startsWith(app.home), codexHome).toBe(true);
    expect(codexHome).not.toBe(join(bare, "codex"));
    expect(await getCodex()).toMatchObject({
      id: "codex",
      connected: true,
      state: "ready",
      account: "asha@example.com, ChatGPT Plus",
    });

    const origin = new URL(app.url).origin;
    const host = new URL(app.url).host;
    await page.route(/.*/, (route) =>
      new URL(route.request().url()).origin === origin ? route.continue() : route.abort(),
    );
    await page.routeWebSocket(
      (url) => url.protocol !== "ws:" || url.host !== host,
      (socket) => socket.close(),
    );
    // Delay the original account's actual RPC response, leaving provider events and
    // subsequent reads live. A second window can discover a different sign-in meanwhile.
    let failOnce = false;
    let hold = false;
    let release: (() => void) | undefined;
    let reads = 0;
    await page.routeWebSocket(
      (url) => url.protocol === "ws:" && url.host === host,
      (socket) => {
        const engine = socket.connectToServer();
        let delayed: string | undefined;
        socket.onMessage((frame) => {
          const { id, op, input } = JSON.parse(String(frame));
          if (failOnce && op === "providers.detect" && input.id === "codex") {
            failOnce = false;
            return socket.send(
              JSON.stringify({ id, error: { code: "unavailable", message: "Synthetic interruption" } }),
            );
          }
          if (hold && op === "providers.detect" && input.id === "codex") delayed = id;
          if (op === "providers.list") reads++;
          engine.send(frame);
        });
        engine.onMessage((frame) => {
          if (delayed && JSON.parse(String(frame)).id === delayed) {
            delayed = undefined;
            release = () => socket.send(frame);
          } else socket.send(frame);
        });
      },
    );
    await page.addInitScript(
      ([serverHost, w]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [serverHost]: w }));
        sessionStorage.setItem("chausar.window-workspace." + serverHost, w);
        localStorage.setItem(
          "chausar.prefs",
          JSON.stringify({ language: sessionStorage.getItem("limits-language") ?? "en", lookedAround: [w] }),
        );
      },
      [host, ws] as const,
    );

    await page.goto(`${app.url}/#token=${app.token}`);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(`${app.url}/settings/ai?show=ai-accounts`);

    const formatReset = (ms: number) =>
      page.evaluate(
        (resetMs) =>
          new Intl.DateTimeFormat("en-IN", {
            timeZone: "America/New_York",
            year: "numeric",
            second: "2-digit",
            day: "numeric",
            month: "short",
            hour: "numeric",
            minute: "2-digit",
            timeZoneName: "short",
          }).format(resetMs),
        ms,
      );

    const firstPrimaryReset = await formatReset(firstPrimaryResetSec * 1000);
    const nextPrimaryReset = await formatReset(nextPrimaryResetSec * 1000);
    const nextWeeklyReset = await formatReset(nextWeeklyResetSec * 1000);
    expect(nextPrimaryReset).not.toBe(firstPrimaryReset);

    const codexRow = page.getByRole("listitem").filter({
      has: page.getByRole("button", { name: "More for Codex", exact: true }),
    });
    await expect(codexRow).toHaveCount(1);
    const limitsList = codexRow.getByRole("list", { name: "Plan limits", exact: true });
    const refresh = codexRow.getByRole("button", { name: "Refresh limits", exact: true });

    await expect(limitsList.getByRole("meter", { name: "5 hours remaining" })).toHaveAttribute(
      "aria-valuenow",
      "76",
    );
    await expect(limitsList.getByRole("listitem").filter({ hasText: "5 hours" })).toContainText(
      `Starts again ${firstPrimaryReset}`,
    );
    await expect(limitsList).toContainText("Weekly reset time has passed. Check again for current usage.");
    await expect(limitsList).not.toContainText("12%");
    await expect(refresh).toBeVisible();

    const rateReadsBefore = countMethod("account/rateLimits/read");
    const threadStartsBefore = countMethod("thread/start");
    const turnStartsBefore = countMethod("turn/start");
    expect(rateReadsBefore).toBeGreaterThanOrEqual(1);
    expect(turnStartsBefore).toBe(1);

    failOnce = true;
    await refresh.press("Enter");
    await expect(codexRow.getByRole("alert")).toContainText("Synthetic interruption");
    await expect(codexRow.getByRole("meter")).toHaveCount(0);
    await expect(codexRow).not.toContainText("76%");
    expect(countMethod("account/rateLimits/read")).toBe(rateReadsBefore);
    writeLimits({ rateLimits: {} });
    await codexRow.getByRole("button", { name: "Try again", exact: true }).press("Enter");
    await expect(codexRow.getByRole("alert")).toHaveCount(0);
    await expect(limitsList).toHaveCount(0);
    await expect(codexRow).toContainText("Usage not reported");
    await expect(codexRow).toContainText("Account · asha@example.com, ChatGPT Plus");
    await expect(refresh).toBeEnabled();
    writeLimits({
      rateLimits: {
        primary: { usedPercent: 67, windowDurationMins: 300, resetsAt: nextPrimaryResetSec },
        secondary: { usedPercent: 12, windowDurationMins: 10_080, resetsAt: nextWeeklyResetSec },
      },
    });

    await refresh.click();

    await expect(limitsList.getByRole("meter", { name: "5 hours remaining" })).toHaveAttribute(
      "aria-valuenow",
      "33",
    );
    await expect(limitsList.getByRole("listitem").filter({ hasText: "5 hours" })).toContainText(
      `Starts again ${nextPrimaryReset}`,
    );
    await expect(limitsList.getByRole("meter", { name: "Weekly remaining" })).toHaveAttribute(
      "aria-valuenow",
      "88",
    );
    await expect(limitsList.getByRole("listitem").filter({ hasText: "Weekly" })).toContainText(
      `Starts again ${nextWeeklyReset}`,
    );
    await expect(limitsList).not.toContainText("76%");
    await expect(limitsList).not.toContainText(firstPrimaryReset);
    await expect(limitsList).not.toContainText("reset time has passed");

    expect(countMethod("account/rateLimits/read")).toBe(rateReadsBefore + 2);
    expect(countMethod("thread/start")).toBe(threadStartsBefore);
    expect(countMethod("turn/start")).toBe(turnStartsBefore);

    const refreshed = await getCodex();
    expect(refreshed.limits).toHaveLength(2);
    expect(refreshed.limits).toMatchObject([
      {
        name: "5 hours",
        used_percent: 67,
        window_minutes: 300,
        resets_at: nextPrimaryResetSec * 1000,
      },
      {
        name: "Weekly",
        used_percent: 12,
        window_minutes: 10_080,
        resets_at: nextWeeklyResetSec * 1000,
      },
    ]);

    // Same readings still update checked_at. The engine need not emit an event.
    await expect(refresh).toBeEnabled();
    const before = reads;
    await refresh.press("Enter");
    await expect.poll(() => reads).toBeGreaterThan(before);
    await expect(refresh).toBeEnabled();
    await page.setViewportSize({ width: 390, height: 780 });
    await page.evaluate(() => sessionStorage.setItem("limits-language", "hi"));
    await page.reload();
    const row = page
      .getByRole("listitem")
      .filter({ has: page.getByRole("button", { name: "Codex के लिए और", exact: true }) });
    const check = row.getByRole("button", { name: "सीमाएँ फिर जाँचें" });
    await expect(row).toContainText("5 घंटे · 33% बाकी");
    await expect(row).toContainText("हफ़्ते भर · 88% बाकी");
    hold = true;
    writeLimits({
      rateLimits: {
        primary: { usedPercent: 100, windowDurationMins: 300, resetsAt: nextPrimaryResetSec },
        credits: { hasCredits: true, unlimited: false },
      },
    });
    await check.press("Enter");
    await expect.poll(() => !!release).toBe(true);
    hold = false;
    await expect(row).toContainText("5 घंटे · 0% बाकी");
    await expect(check).toBeDisabled();
    const previous = (await getCodex()).continuity?.account_revision;
    expect(previous).toBeTruthy();
    writeLimits({ email: "meera@example.test", rateLimits: {} });
    await app.call("providers.detect", { id: "codex" }, ws);
    await expect(row).toContainText("खाता · meera@example.test");
    await expect(row).toContainText("इस्तेमाल की जानकारी उपलब्ध नहीं है");
    expect((await getCodex()).continuity?.account_revision).not.toBe(previous);
    await expect(check).toBeEnabled();
    const atSwitch = reads;
    release!();
    await expect.poll(() => reads).toBeGreaterThan(atSwitch);
    await expect(row).toContainText("खाता · meera@example.test");
    await expect(row).not.toContainText(/asha@|0% बाकी|क्रेडिट/);
    writeLimits({
      email: "meera@example.test",
      rateLimits: {
        primary: { usedPercent: 39, windowDurationMins: 300, resetsAt: nextPrimaryResetSec },
        secondary: { usedPercent: 100, windowDurationMins: 10080, resetsAt: passedWeeklyResetSec },
        credits: { hasCredits: false, unlimited: false },
      },
    });
    await check.press("Enter");
    await expect(row).toContainText("5 घंटे · 61% बाकी");
    await expect(row).toContainText("की सीमा फिर शुरू होने का समय बीत गया है");
    await expect(row).not.toContainText(/asha@|100%|क्रेडिट|Buy credits/);
    expect(await row.evaluate((e) => e.getBoundingClientRect().left + e.scrollWidth <= innerWidth)).toBe(
      true,
    );
    expect(countMethod("thread/start")).toBe(threadStartsBefore);
    expect(countMethod("turn/start")).toBe(turnStartsBefore);
    // The same check recovers from a stopped app-server, then distinguishes
    // an expired login. Neither state may reuse the previous plan or run a test.
    const report = (problem?: RateLimitsPayload["problem"]) =>
      writeLimits({
        email: "meera@example.test",
        problem,
        rateLimits: { primary: { usedPercent: 46, windowDurationMins: 300, resetsAt: nextPrimaryResetSec } },
      });
    report("stopped");
    await check.press("Enter");
    await expect(row).toContainText("OpenAI से संपर्क नहीं हो पाया");
    await expect(row.getByRole("meter")).toHaveCount(0);
    report();
    await row.getByRole("button", { name: /^फिर जाँचें.*Codex/ }).press("Enter");
    await expect(row).toContainText("5 घंटे · 54% बाकी");
    await expect(row).toContainText("अभी किसी मॉडल ने जवाब नहीं दिया");
    report("expired");
    await check.press("Enter");
    await expect(row).toContainText("ChatGPT साइन इन खत्म हो गया");
    await expect(row.getByRole("button", { name: /^साइन इन करें.*Codex/ })).toBeVisible();
    await expect(row).not.toContainText(/meera@|46%|39%/);
    await expect(page.locator("#setting-default-ai").getByRole("link", { name: "चैट शुरू करें" })).toHaveCount(0);
    await row.scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath("expired.png") });
    expect(countMethod("turn/start")).toBe(turnStartsBefore);
    expect(countMethod("account/login/start")).toBe(0);
  } finally {
    await app.kill();
    app.stop();
    rmSync(bare, { recursive: true, force: true });
  }
});
