/**
 * Each worker gets the real engine on a throwaway home, serving the built app, and a stand-in AI.
 * No AI program of this computer is visible to it, and OpenAI's address is the stand-in's before any
 * key is typed, so nothing here can reach a real account.
 *
 *   npm run build && cargo build -p chausar-cli && npm run e2e
 */
import { testPort } from "./loopback";
import { DatabaseSync } from "node:sqlite";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { type Page, test as base, expect } from "@playwright/test";
import { KEYS, StandInAi } from "./ai";
import { type World, startEngine } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;

export type Stage = World & {
  ai: StandInAi;
  /** A new workspace of its own, so tests do not see each other's work. */
  /** A media connection row with no key. The owner can review prices without sending anything. */
  workspace(name: string, with_?: { gemini?: boolean; fal?: boolean }): Promise<string>;
  open(page: Page, path?: string, workspace?: string): Promise<void>;
};
type Connected = { id: string; base_url?: string | null; connected: boolean };
export const reviewModel = "gpt-4o-mini";
export const reviewProvider = "review-fixture";

async function stage(slot: number, reviews = false, clientApis = false): Promise<Stage> {
  if (!existsSync(join(ui, "index.html"))) throw new Error("Build the app first: npm run build");
  const bare = mkdtempSync(join(tmpdir(), "chausar-bare-"));
  mkdirSync(join(bare, "bin"));
  const discard = () => rmSync(bare, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  const ai = new StandInAi(testPort(40 + slot));
  if (reviews) ai.models = [reviewModel];
  const world = await (async () => {
    await ai.start();
    const env: Record<string, string> = {
      HOME: bare,
      PATH: "/usr/bin:/bin",
      CHAUSAR_MCP_CLIENT: String(clientApis),
      CHAUSAR_OPENAI_COMPAT: String(clientApis),
      // Synthetic meeting fixtures use recorded captions without an incoming webhook.
      CHAUSAR_RECALL_STREAMING_WEBHOOK_ORIGIN: "",
      CHAUSAR_RECALL_STREAMING_WEBHOOK_SIGNING_SECRET: "",
    };
    if (reviews) {
      env.CHAUSAR_E2E_REVIEW_STAND_IN_PORT = String(ai.port);
      env.CHAUSAR_KEY = "file";
      env.NO_PROXY = "127.0.0.1";
    }
    return startEngine(testPort(slot), { ui, env });
  })().catch(async (e) => {
    await ai.stop();
    discard();
    throw e;
  });
  const stop = () => {
    world.stop();
    discard();
  };
  try {
    if (reviews) {
      const providers = (await world.call("providers.list", {})) as Connected[];
      if (!providers.some(({ id }) => id === reviewProvider))
        throw new Error("Build the debug engine with the loopback review fixture to run these tests");
      await world.call("providers.connect", { id: reviewProvider });
    } else {
      // Connecting and switching off again leaves the address and no key.
      await world.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good });
      const off = (await world.call("providers.disconnect", { id: "openai" })) as Connected;
      if (off.base_url !== ai.url || off.connected) throw new Error("OpenAI does not point at the stand-in");
    }
  } catch (e) {
    // Otherwise the engine lives on and keeps the port from the next run.
    await ai.stop();
    stop();
    throw e;
  }
  return {
    ...world,
    get url() {
      return world.url;
    },
    stop,
    ai,
    async workspace(name, with_) {
      const w = (await world.call("workspaces.create", { name, kind: "business" })) as { id: string };
      for (const [connector, label, media] of [
        ["gemini", "Google Gemini", "gemini_images"],
        ["fal", "fal", "fal"],
      ] as const) {
        if (!with_?.[connector]) continue;
        const db = new DatabaseSync(join(world.home, "chausar.sqlite"));
        db.exec("PRAGMA busy_timeout = 4000");
        const now = Date.now();
        db.prepare(
          `INSERT INTO connections(id, workspace_id, connector, label, method, state, scopes, config, created_at, updated_at)
           VALUES (?, ?, ?, ?, 'api_key', 'ready', '[]', '{}', ?, ?)`,
        ).run(`con_${connector}_${w.id}`, w.id, connector, label, now, now);
        // No media credential is ever stored. Also route these adapters to loopback.
        db.prepare("INSERT OR REPLACE INTO settings(key, value, updated_at) VALUES (?, ?, ?)").run(
          `content.provider.${media}.base_url`,
          JSON.stringify(ai.url),
          now,
        );
        db.close();
      }
      return w.id;
    },
    async open(page, path = "/", workspace) {
      if (workspace)
        await page.addInitScript(
          ([host, ws]) => {
            localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
            sessionStorage.setItem("chausar.window-workspace." + host, ws);
          },
          [new URL(world.url).host, workspace] as const,
        );
      // A new browser context occasionally loses its initial local connection.
      // Retry only that first GET, once, after verifying the same authenticated
      // engine is still alive. Never retry a task or a failed assertion.
      const enter = () => page.goto(`${world.url}/#token=${world.token}`);
      try {
        await enter();
      } catch (error) {
        if (!/net::ERR_CONNECTION_(RESET|REFUSED)\b/.test(String(error))) throw error;
        await world.call("workspaces.list", {});
        console.warn("Lost the first connection to the test engine. Reopening the start page once.");
        await enter();
      }
      await expect(page.locator("main").first()).toBeVisible();
      if (path !== "/") await page.goto(world.url + path);
    },
  };
}

// Tests that kill both engines must leave the worker's shared engine alone.
async function isolated(
  slot: number,
  give: (s: Stage) => Promise<void>,
  reviews = false,
  clientApis = false,
) {
  const s = await stage(slot, reviews, clientApis);
  try {
    await give(s);
  } finally {
    await s.ai.stop();
    s.stop();
  }
}

/** Reuse the engine and its connection. A test's model behaviour and captured input
 * must never affect another workspace (e.g. "Brief" in a campaign planner prompt). */
export const test = base.extend<
  { fresh: Stage; second: Stage; app: Stage; reviewApp: Stage; clientApiApp: Stage },
  { shared: Stage }
>({
  app: async ({ shared }, give) => {
    shared.ai.turns = [];
    shared.ai.asked = null;
    shared.ai.seen = [];
    await give(shared);
  },
  // oxlint-disable-next-line no-empty-pattern
  fresh: async ({}, give, info) => isolated(20 + info.workerIndex, give),
  // oxlint-disable-next-line no-empty-pattern
  second: async ({}, give, info) => isolated(100 + info.workerIndex, give),
  // oxlint-disable-next-line no-empty-pattern
  reviewApp: async ({}, give, info) => isolated(180 + info.workerIndex, give, true),
  // oxlint-disable-next-line no-empty-pattern
  clientApiApp: async ({}, give, info) => isolated(220 + info.workerIndex, give, false, true),
  shared: [
    // oxlint-disable-next-line no-empty-pattern
    async ({}, give, info) => {
      const s = await stage(info.workerIndex);
      try {
        await s.call("providers.connect", { id: "openai", key: KEYS.good });
        await give(s);
      } finally {
        await s.ai.stop();
        s.stop();
      }
    },
    { scope: "worker" },
  ],
});
// Home keeps the editor usable while it checks the recipient. Enter during
// that check intentionally leaves the draft unsent (see home-recipient).
export async function sendFromHome(page: Page, request: string) {
  const draft = page.getByRole("main").getByRole("textbox").first();
  await draft.fill(request);
  await expect(page.getByRole("button", { name: /^(Send|भेजें)$/ })).toBeEnabled();
  await draft.press("Enter");
}

export { KEYS, expect };
