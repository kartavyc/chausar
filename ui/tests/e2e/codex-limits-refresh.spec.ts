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
  rateLimits: {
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
        account: { type: "chatgpt", email: "asha@example.com", planType: "plus" },
        requiresOpenaiAuth: true,
      });
    } else if (m.method === "account/rateLimits/read") {
      ok(JSON.parse(fs.readFileSync(${JSON.stringify(limitsFile)}, "utf8")));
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
    await page.addInitScript(
      ([serverHost, w]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [serverHost]: w }));
        sessionStorage.setItem("chausar.window-workspace." + serverHost, w);
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "en", lookedAround: [w] }));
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

    await expect(limitsList).toContainText(`5 hours: 24% used, starts again ${firstPrimaryReset}`);
    await expect(limitsList).toContainText("Weekly reset time has passed. Check again for current usage.");
    await expect(limitsList).not.toContainText("88%");
    await expect(refresh).toBeVisible();

    const rateReadsBefore = countMethod("account/rateLimits/read");
    const threadStartsBefore = countMethod("thread/start");
    const turnStartsBefore = countMethod("turn/start");
    expect(rateReadsBefore).toBeGreaterThanOrEqual(1);
    expect(turnStartsBefore).toBe(1);

    writeLimits({ rateLimits: {} });
    await refresh.click();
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

    await expect(limitsList).toContainText(`5 hours: 67% used, starts again ${nextPrimaryReset}`);
    await expect(limitsList).toContainText(`Weekly: 12% used, starts again ${nextWeeklyReset}`);
    await expect(limitsList).not.toContainText("24%");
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
  } finally {
    await app.kill();
    app.stop();
    rmSync(bare, { recursive: true, force: true });
  }
});
