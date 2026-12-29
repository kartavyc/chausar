/**
 * AI programs that must be asked about, against the real engine and stand-ins for Hermes, OpenCode
 * and Gemini CLI that speak the Agent Client Protocol. No real program is started: the engine's home
 * and HOME are throwaway folders, and only the stand-ins are on its path.
 *
 *   SHOTS=../docs/verification/providers/screens npx playwright test tests/e2e/ai-programs.spec.ts
 */
import { testPort } from "./loopback";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import type { NoticeLine, NoticesNow, Provider } from "../../src/contracts";
import { startEngine } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const shots = process.env.SHOTS;

/** One program for all three, told apart by its name. It writes down every start. */
const standIn = (log: string) => `#!${process.execPath}
const fs = require("fs"), path = require("path"), net = require("net");
const name = path.basename(process.argv[1]);
const log = ${JSON.stringify(log)};
try { fs.appendFileSync(path.join(log, name + ".starts"), "started\\n"); } catch {}
const home = process.env.HOME || "";
const signed = () => name === "hermes" || fs.existsSync(path.join(log, name + ".signed")) || fs.existsSync(path.join(home, "signed"));
const say = (m) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...m }) + "\\n");
// Shut in, it asks for an address of its own on every turn after the first.
function reach(done) {
  const counted = path.join(home, "turns");
  const n = (Number(fs.existsSync(counted) ? fs.readFileSync(counted, "utf8") : 0) || 0) + 1;
  fs.writeFileSync(counted, String(n));
  const proxy = process.env.HTTPS_PROXY;
  if (name !== "gemini" || n < 2 || !proxy) return done(true);
  const u = new URL(proxy);
  const c = net.connect(Number(u.port), u.hostname, () => c.write("CONNECT api.example.test:443 HTTP/1.1\\r\\nHost: api.example.test\\r\\n\\r\\n"));
  let got = "";
  c.on("data", (d) => { got += d; if (got.includes("\\r\\n")) { c.destroy(); done(!got.startsWith("HTTP/1.1 403")); } });
  c.on("error", () => done(false));
}
const zen = name === "opencode" && fs.existsSync(path.join(log, "zen"));
let model = name === "hermes" ? "first:shared" : "opencode-go/fixture";
let buf = "", waiting = null;
process.stdin.on("data", (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf("\\n")) >= 0) {
    const line = buf.slice(0, i); buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    const m = JSON.parse(line);
    if (m.id === undefined) continue;
    // The owner's answer to what it asked to run.
    if (!m.method) {
      if (m.id !== "ask-make" || !waiting) continue;
      const chose = (m.result && m.result.outcome && (m.result.outcome.optionId || m.result.outcome.outcome)) || "none";
      fs.writeFileSync(path.join(log, name + ".answer"), chose);
      say({ method: "session/update", params: { sessionId: "s1", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: chose === "yes" ? "Built." : "Not built." } } } });
      say({ id: waiting, result: { stopReason: "end_turn" } });
      waiting = null;
      continue;
    }
    const ok = (result) => say({ id: m.id, result });
    if (m.method === "session/prompt" && JSON.stringify(m.params.prompt).includes("Please run make")) {
      waiting = m.id;
      say({ id: "ask-make", method: "session/request_permission", params: { sessionId: "s1",
        toolCall: { toolCallId: "c1", kind: "execute", title: "Run make", rawInput: { command: "make menu" } },
        options: [{ optionId: "always", name: "Always", kind: "allow_always" }, { optionId: "yes", name: "Yes", kind: "allow_once" }, { optionId: "no", name: "No", kind: "reject_once" }] } });
      continue;
    }
    if (m.method === "initialize") ok({ protocolVersion: 1, agentCapabilities: { auth: { status: {} } }, authMethods: [], agentInfo: { name, version: "0.0.1" } });
    else if (m.method === "auth/status") {
      const status = { state: signed() ? "authenticated" : "unauthenticated" };
      const signIn = path.join(log, name + ".subscription");
      if (fs.existsSync(signIn)) status._meta = { "chausar.dev/subscriptionSignIn": JSON.parse(fs.readFileSync(signIn, "utf8")) };
      ok(status);
    }
    else if (zen && m.method === "session/new") ok({ sessionId: "s1", models: {
      currentModelId: model,
      availableModels: [
        "opencode-go/fixture",
        "opencode/big-pickle",
        "opencode/beam-free",
        ...(fs.existsSync(path.join(log, "opencode.go")) ? ["opencode-go/added"] : []),
      ].map(modelId => ({ modelId, name: modelId }))
    } });
    else if (name === "hermes" && m.method === "session/new") ok({ sessionId: "s1", models: {
      currentModelId: model,
      availableModels: ["first:shared", "second:shared"].map(modelId => ({ modelId, name: "Shared" }))
    }, modes: { currentModeId: "code", availableModes: [{ id: "code", name: "Code" }, { id: "plan", name: "Plan" }] } });
    else if ((zen || name === "hermes") && m.method === "session/set_model") { model = m.params.modelId; ok({}); }
    else if (m.method === "session/new" && !signed()) say({ id: m.id, error: { code: -32000, message: "Authentication required" } });
    else if (m.method === "session/new") ok({ sessionId: "s1", modes: { currentModeId: "code", availableModes: [{ id: "code", name: "Code" }, { id: "plan", name: "Plan" }] } });
    else if (m.method === "session/prompt") reach((fine) => {
      if (name === "opencode" || name === "hermes") fs.appendFileSync(path.join(log, name + ".prompts"), model + "\\n");
      if (!fine) return say({ id: m.id, error: { code: -32603, message: "Could not reach api.example.test" } });
      say({ method: "session/update", params: { sessionId: "s1", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "ready" } } } });
      ok({ stopReason: "end_turn" });
    });
    else ok({});
  }
});
process.stdin.on("end", () => process.exit(0));
`;

/** Codex's app server, signed out, as an empty folder of its own leaves it. It writes down its folder. */
const codexStandIn = (log: string) => `#!${process.execPath}
const fs = require("fs"), path = require("path");
fs.writeFileSync(${JSON.stringify(log)} + "/codex.home", process.env.CODEX_HOME || "");
const say = (m) => process.stdout.write(JSON.stringify(m) + "\\n");
const signed = () => fs.existsSync(${JSON.stringify(log)} + "/codex.signed");
let buf = "";
process.stdin.on("data", (d) => {
  buf += d;
  let i;
  while ((i = buf.indexOf("\\n")) >= 0) {
    const line = buf.slice(0, i); buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    const m = JSON.parse(line);
    if (m.id === undefined) continue;
    const ok = (result) => say({ id: m.id, result });
    if (m.method === "initialize") ok({ userAgent: "chausar/0.178.0 (Mac OS)" });
    else if (m.method === "config/read") ok({ config: { cli_auth_credentials_store: "file" } });
    else if (m.method === "account/read")
      ok({ account: signed() ? { type: "chatgpt", email: "asha@example.com", planType: "plus" } : null, requiresOpenaiAuth: true });
    else if (m.method === "account/login/start") {
      ok({ type: "chatgpt", loginId: "l1", authUrl: "https://auth.openai.com/oauth/authorize?test=1" });
      const look = setInterval(() => {
        if (!signed()) return;
        clearInterval(look);
        say({ method: "account/login/completed", params: { loginId: "l1", success: true } });
        say({ method: "account/updated", params: { authMode: "chatgpt" } });
      }, 100);
    }
    else if (m.method === "model/list")
      ok({ data: signed() ? [{ id: "m1", model: "m1", displayName: "M1", isDefault: true, hidden: false, supportedReasoningEfforts: [], defaultReasoningEffort: "medium", inputModalities: ["text"] }] : [], nextCursor: null });
    else if (m.method === "thread/start") ok({ thread: { id: "t1" }, model: "m1", activePermissionProfile: { id: "chausar" } });
    else if (m.method === "turn/start") {
      fs.appendFileSync(${JSON.stringify(log)} + "/codex.asked", "x");
      ok({ turn: { id: "u1", status: "inProgress" } });
      const note = (method, params) => say({ method, params: { threadId: "t1", turnId: "u1", ...params } });
      note("item/agentMessage/delta", { itemId: "i1", delta: "OK" });
      note("item/completed", { item: { type: "agentMessage", id: "i1", text: "OK", phase: null } });
      note("turn/completed", { turn: { id: "u1", status: "completed", error: null } });
    }
    else ok({});
  }
});
process.stdin.on("end", () => process.exit(0));
`;

type P = {
  id: string;
  connected: boolean;
  state: string;
  works_here?: boolean | null;
  fix?: { kind: string; hosts?: string[] } | null;
};

// The phone layout puts settings on pages of their own, so each width goes through all of it.
const widths = [
  [1440, 900],
  [390, 844],
] as const;
for (const language of ["en", "hi"] as const)
  for (const scheme of ["light", "dark"] as const)
    for (const [width, height] of widths)
      test(`programs that must be asked about, ${language} ${scheme} ${width}`, async ({ page }, info) => {
        test.setTimeout(150_000);
        const bare = mkdtempSync(join(tmpdir(), "chausar-programs-"));
        const log = join(bare, "log");
        mkdirSync(join(bare, "bin"));
        mkdirSync(log);
        for (const name of ["hermes", "opencode", "gemini"]) {
          writeFileSync(join(bare, "bin", name), standIn(log));
          chmodSync(join(bare, "bin", name), 0o755);
        }
        writeFileSync(join(bare, "bin", "codex"), codexStandIn(log));
        chmodSync(join(bare, "bin", "codex"), 0o755);
        const app = await startEngine(testPort(60 + info.workerIndex), {
          ui,
          env: { HOME: bare, PATH: "/usr/bin:/bin", CODEX_HOME: join(bare, "codex") },
        });
        try {
          const ws = (
            (await app.call("workspaces.create", { name: "Kaveri Dental Studio", kind: "business" })) as {
              id: string;
            }
          ).id;
          const one = async (id: string) =>
            ((await app.call("providers.list", {}, ws)) as P[]).find((p) => p.id === id) as P;
          const starts = (name: string) => existsSync(join(log, `${name}.starts`));
          await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
          await page.setViewportSize({ width, height });
          await page.addInitScript(
            ([host, w, l]) => {
              localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: w }));
              localStorage.setItem("chausar.prefs", JSON.stringify({ language: l }));
            },
            [new URL(app.url).host, ws, language] as const,
          );
          // The first start lists them too, with the same rows.
          await page.goto(`${app.url}/#token=${app.token}`);
          await expect(page.locator("main").first()).toBeVisible();
          const row = (name: string) =>
            page.getByRole("listitem").filter({
              hasText: name,
              ...(name === "OpenCode" ? { hasNotText: "OpenCode Go" } : {}),
            });
          const shoot = async (what: string) => {
            expect
              .soft(await page.evaluate(() => document.body.scrollWidth), what)
              .toBeLessThanOrEqual(width);
            if (!shots) return;
            await page.waitForTimeout(300);
            await page.screenshot({ path: join(shots, `${what}-${width}-${scheme}-${language}.png`) });
          };
          const words = language === "en";
          // The window closes by itself once the engine sees the sign-in, often before anybody can press.
          const connectIfAsked = async () => {
            const press = dialog.getByRole("button", { name: words ? "Connect" : "जोड़ें", exact: true });
            await press.click({ timeout: 3000 }).catch(() => undefined);
            await expect(dialog).toBeHidden({ timeout: 30_000 });
          };
          const use = (name: string) => row(name).getByRole("button").first();
          // The check finishes on the server before the row has necessarily refreshed.
          // Its overflow menu can briefly be the only button in that row.
          const signIn = (name: string) =>
            row(name).getByRole("button", {
              name: (words ? "Sign in " : "साइन इन करें ") + name,
              exact: true,
            });
          await expect(row("Hermes")).toBeVisible({ timeout: 20_000 });
          await expect(row("OpenCode")).toBeVisible();
          await shoot("1-found");

          // Hermes: what connecting does is read first, and No starts nothing.
          await use("Hermes").click();
          const dialog = page.getByRole("dialog");
          await expect(dialog).toContainText(words ? "empty session" : "खाली सत्र");
          await shoot("2-agree");
          await dialog.getByRole("button").first().click(); // Cancel
          await expect(dialog).toBeHidden();
          expect(starts("hermes"), "No started nothing").toBe(false);
          expect((await one("hermes")).connected).toBe(false);

          await use("Hermes").click();
          await dialog.getByRole("button").last().click(); // Agree and connect
          await dialog.getByRole("radio", { name: "second:shared" }).check();
          expect((await one("hermes")).state).toBe("unhealthy");
          expect(existsSync(join(log, "hermes.prompts"))).toBe(false);
          await dialog
            .getByRole("button", { name: words ? "Test and use by default" : "जाँचें और डिफ़ॉल्ट बनाएँ" })
            .click();
          await expect.poll(async () => (await one("hermes")).state, { timeout: 30_000 }).toBe("ready");
          await expect(dialog).toBeHidden();
          expect(readFileSync(join(log, "hermes.prompts"), "utf8").trim()).toBe("second:shared");
          expect(starts("hermes")).toBe(true);
          await page.getByRole("button", { name: words ? "AI settings" : "AI सेटिंग", exact: true }).click();
          // It does no work for this business until the owner switches it on, here.
          const allow = row("Hermes").getByRole("switch");
          await expect(allow).not.toBeChecked();
          await shoot("3-connected");
          await allow.click();
          await dialog
            .getByRole("button", { name: words ? "Allow for this business" : "इस कारोबार के लिए अनुमति दें" })
            .click();
          await expect.poll(async () => (await one("hermes")).works_here).toBe(true);
          await expect(allow).toBeChecked();

          // A plan's limits, as Codex reports them. No stand-in reports any, so they are written in
          // here, only to see how the card holds them.
          const now = Date.now();
          const limits = [
            { name: "5 hours", used_percent: 23, window_minutes: 300, resets_at: now + 2 * 3_600_000 },
            { name: "Weekly", used_percent: 61, window_minutes: 10_080, resets_at: now + 3 * 86_400_000 },
          ];
          const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
          db.exec("PRAGMA busy_timeout = 4000");
          db.prepare("UPDATE providers SET limits = ? WHERE id = 'hermes'").run(JSON.stringify(limits));
          db.close();
          await page.reload();
          await expect(
            row("Hermes").getByRole("list", { name: words ? "Plan limits" : "प्लान की सीमाएँ" }),
          ).toContainText("23");
          await shoot("3-limits");

          // OpenCode: signed out. Its own command, then Connect, which asks first.
          await use("OpenCode").click();
          await expect(dialog).toContainText(
            /cannot limit them on this computer|इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता/,
          );
          await dialog.getByRole("button").last().click();
          await expect
            .poll(async () => (await one("opencode")).state, { timeout: 30_000 })
            .toBe("needs_sign_in");
          await signIn("OpenCode").click();
          await expect(dialog).toContainText(
            /cannot limit them on this computer|इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता/,
          );
          await expect(dialog.locator("code, pre")).toHaveCount(0);
          await dialog
            .getByRole("button", { name: words ? "Agree and sign in" : "सहमति दें और साइन इन करें", exact: true })
            .click();
          await expect(dialog.locator("code, pre").first()).toContainText("opencode auth login");
          await shoot("4-sign-in-command");
          writeFileSync(join(log, "opencode.signed"), "yes"); // what running the command does
          await dialog.getByRole("button", { name: words ? "Connect" : "जोड़ें", exact: true }).click();
          await expect(dialog).toContainText(
            /cannot limit them on this computer|इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता/,
          );
          await dialog
            .getByRole("button", { name: words ? "Agree and connect" : "ठीक है, जोड़ें", exact: true })
            .click();
          await expect(dialog).toBeHidden({ timeout: 30_000 });
          const testModel = row("OpenCode").getByRole("button", {
            name: words ? "Test configured model" : "सेट किया गया मॉडल परखें",
          });
          await expect(testModel).toBeVisible();
          expect((await one("opencode")).state).not.toBe("ready");
          expect(existsSync(join(log, "opencode.prompts"))).toBe(false);
          await testModel.click();
          await expect.poll(async () => (await one("opencode")).state, { timeout: 30_000 }).toBe("ready");
          expect(readFileSync(join(log, "opencode.prompts"), "utf8").trim().split("\n")).toHaveLength(1);

          // Even a confined program needs consent before preparing a login.
          await use("Gemini CLI").click();
          await expect
            .poll(async () => (await one("gemini-cli")).state, { timeout: 30_000 })
            .toBe("needs_sign_in");
          expect((await one("gemini-cli")).fix?.kind).toBe("sign_in");
          await signIn("Gemini CLI").click();
          await expect(dialog).toContainText("Gemini CLI");
          await expect(dialog.locator("code, pre")).toHaveCount(0);
          await dialog
            .getByRole("button", { name: words ? "Agree and sign in" : "सहमति दें और साइन इन करें", exact: true })
            .click();
          const command = dialog.locator("code, pre").first();
          await expect(command).toContainText("HOME='");
          await shoot("5-sign-in-shut-in");
          const place = readdirSync(app.home, { recursive: true, withFileTypes: true }).find(
            (d) => d.isDirectory() && d.name.startsWith("sign-in"),
          );
          if (!place) throw new Error("No sign-in place was made");
          writeFileSync(join(place.parentPath, place.name, "signed"), "yes");
          await connectIfAsked();
          await expect.poll(async () => (await one("gemini-cli")).state, { timeout: 30_000 }).toBe("ready");

          // Asked again, it wants an address nobody allowed. The owner sees which, and allows it.
          await app.call("providers.test", { id: "gemini-cli" }, ws);
          await expect
            .poll(async () => (await one("gemini-cli")).fix?.kind, { timeout: 30_000 })
            .toBe("allow_hosts");
          expect((await one("gemini-cli")).fix?.hosts).toEqual(["api.example.test"]);
          await page.reload();
          await use("Gemini CLI").click();
          await expect(dialog).toContainText("api.example.test");
          await shoot("6-allow-hosts");
          await dialog.getByRole("button").last().click();
          await expect.poll(async () => (await one("gemini-cli")).state, { timeout: 30_000 }).toBe("ready");
          await expect(dialog).toBeHidden();
          await shoot("7-all-connected");

          // Codex: Chausar's own folder, never the one in the environment it was started in, and
          // the card says why it asks for a sign-in of its own.
          await app.call("providers.detect", { id: "codex" }, ws);
          await expect
            .poll(async () => (await one("codex")).state, { timeout: 30_000 })
            .toBe("needs_sign_in");
          const folder = readFileSync(join(log, "codex.home"), "utf8");
          expect(folder.startsWith(app.home), folder).toBe(true);
          expect(folder).not.toBe(join(bare, "codex"));
          await page.reload();
          await expect(row("Codex")).toContainText(
            words ? "Chausar keeps its own Codex sign-in" : "Chausar का Codex साइन इन अलग रहता है",
          );
          await row("Codex").scrollIntoViewIfNeeded();
          await shoot("8-codex-own-sign-in");

          // Signing in started and cancelled: back where it was, with no sign of trouble.
          await app.call("providers.connect", { id: "codex" }, ws).catch(() => undefined);
          await app.call("providers.sign_in_cancel", { id: "codex" }, ws).catch(() => undefined);
          await page.reload();
          await expect(row("Codex")).toContainText(
            words ? "Chausar keeps its own Codex sign-in" : "Chausar का Codex साइन इन अलग रहता है",
          );
          await expect(row("Codex").locator(".text-fail")).toHaveCount(0);
          await row("Codex").scrollIntoViewIfNeeded();
          await shoot("8-codex-cancelled");

          // Signing in finished in the browser: the window goes away by itself, and Codex was asked
          // its one question once.
          await row("Codex")
            .getByRole("button", { name: words ? /^Sign in/ : /^साइन इन/ })
            .click();
          const signing = page.getByRole("dialog");
          await expect(signing).toContainText("Codex");
          await expect(signing.getByRole("link")).toHaveCount(0);
          await signing
            .getByRole("button", { name: words ? "Agree and sign in" : "सहमति दें और साइन इन करें", exact: true })
            .click();
          await expect(signing.getByRole("link")).toHaveAttribute("href", /^https:\/\/auth\.openai\.com\//);
          await shoot("8-codex-signing-in");
          writeFileSync(join(log, "codex.signed"), "yes"); // what finishing on the page does
          await expect(signing).toBeHidden({ timeout: 30_000 });
          await expect.poll(async () => (await one("codex")).state, { timeout: 30_000 }).toBe("ready");
          await page.waitForTimeout(1500);
          expect(readFileSync(join(log, "codex.asked"), "utf8")).toBe("x");

          // Hermes asks to run a command by itself. The owner's card says what and that nothing
          // holds it; the answer goes back to Hermes alone.
          const agents = (await app.call("agents.list", {}, ws)) as { id: string; lead: boolean }[];
          const lead = agents.find((a) => a.lead)!.id;
          await app.call("agents.update", { id: lead, provider_id: "hermes" }, ws);
          const conv = ((await app.call("conversations.create", { agent_ids: [lead] }, ws)) as { id: string })
            .id;
          await app.call(
            "messages.send",
            { conversation_id: conv, text: "Please run make for the menu." },
            ws,
          );
          await page.goto(`${app.url}/chat/${conv}`);
          await expect(page.getByText("make menu").first()).toBeVisible({ timeout: 30_000 });
          await shoot("9-own-request");
          const pending = (await app.call("approvals.list", { state: "pending" }, ws)) as {
            id: string;
            tool: string;
          }[];
          expect(pending.map((a) => a.tool)).toEqual(["runs.own_tool"]);
          await app.call("approvals.answer", { id: pending[0]!.id, approve: false }, ws);
          await expect.poll(() => existsSync(join(log, "hermes.answer")), { timeout: 30_000 }).toBe(true);
          expect(readFileSync(join(log, "hermes.answer"), "utf8")).toBe("no");
        } finally {
          app.stop();
          rmSync(bare, { recursive: true, force: true });
        }
      });

test("a Hindi desktop sign-in warning opens the matching AI and rejects a stale click", ({ page }) =>
  signInWarning(page, "hi"));
test("a narrow English desktop sign-in warning follows the current login until expiry", ({ page }) =>
  signInWarning(page, "en"));

async function signInWarning(page: Page, language: "en" | "hi") {
  const hindi = language === "hi";
  if (!hindi) await page.setViewportSize({ width: 390, height: 780 });
  test.setTimeout(60_000);
  const bare = mkdtempSync(join(tmpdir(), "chausar-sign-in-"));
  const bin = join(bare, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "hermes"), standIn(bare), { mode: 0o755 });
  const now = Date.now();
  writeFileSync(
    join(bare, "hermes.subscription"),
    JSON.stringify({ signedInAt: now - 86_400_000, expiresAt: now + 86_400_000 }),
  );
  const app = await startEngine(0, { ui, env: { HOME: bare, PATH: "/usr/bin:/bin" } }).catch((error) => {
    rmSync(bare, { recursive: true, force: true });
    throw error;
  });
  try {
    const ws = (
      (await app.call("workspaces.create", { name: "Garden", kind: "business", language })) as {
        id: string;
      }
    ).id;
    // This fixture exercises an actionable warning, even during local quiet hours.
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
    const providers = (await app.call("providers.list", {}, ws)) as Provider[];
    const warning = providers.find((provider) => provider.id === "hermes")?.before_connect;
    expect(warning).toBeTruthy();
    await app.call("providers.connect", { id: "hermes", agreed: true, reviewed_access: warning }, ws);
    await app.call("providers.test", { id: "hermes", model: "first:shared" }, ws);
    const reviewed = ((await app.call("providers.list", {}, ws)) as Provider[]).find(
      (p) => p.id === "hermes",
    )?.work_revision;
    expect(reviewed).toBeTruthy();
    await app.call("providers.allow_work", { id: "hermes", allowed: true, reviewed }, ws);
    await app.call("providers.set_default", { id: "hermes" }, ws);
    const routine = (await app.call(
      "routines.save",
      { title: "Check the nursery", schedule: { every: "3d" }, do: { prompt: "Count saplings" } },
      ws,
    )) as { id: string };
    const warnings = async () =>
      ((await app.call("notices.list", { language }, ws)) as NoticesNow).list.filter(
        (n) => n.kind === "ai_sign_in",
      );
    const [notice] = await warnings();
    expect(notice).toMatchObject({
      title: hindi ? "AI का साइन-इन जल्द खत्म होगा" : "AI sign-in expires soon",
      path: "/settings/ai?provider=hermes",
    });
    expect(notice!.body).toContain("Hermes");
    await page.addInitScript(
      ({ host, ws, language }) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
        localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
        let click: unknown;
        let listener: (() => void) | undefined;
        Object.assign(window, {
          __TAURI__: {
            event: {
              listen: async (event: string, fn: () => void) => {
                if (event === "notice-clicked") listener = fn;
                return () => {
                  if (listener === fn) listener = undefined;
                };
              },
            },
            core: {
              invoke: async (name: string) => {
                if (name !== "take_notice") throw Error("unsupported");
                const pending = click;
                click = undefined;
                return pending;
              },
            },
          },
          noticeReady: () => !!listener,
          clickNotice: (target: unknown) => {
            window.__CHAUSAR__ = JSON.parse(localStorage.getItem("chausar.servers")!).servers[0];
            click = target;
            listener?.();
          },
        });
      },
      { host: new URL(app.url).host, ws, language },
    );
    await page.goto(`${app.url}/#token=${app.token}`);
    await page.waitForFunction(() => (window as unknown as { noticeReady: () => boolean }).noticeReady());
    const click = (line: NoticeLine) =>
      page.evaluate(
        ({ ws, line }) =>
          (window as unknown as { clickNotice: (target: unknown) => void }).clickNotice({
            workspace_id: ws,
            key: line.key,
            kind: line.kind,
            revision: line.things[0],
            at: line.at,
          }),
        { ws, line },
      );
    await click(notice!);
    await expect(page).toHaveURL(/\/settings\/ai\?provider=hermes$/);
    const row = page.getByRole("listitem", { name: "Hermes" });
    await expect(row).toBeFocused();
    await expect(row).toContainText(
      hindi ? "आगे बढ़ने से पहले खाता जाँच लें" : "Check the account before continuing.",
    );
    const renew = page.getByRole("button", {
      name: hindi ? /फिर साइन इन करें.*Hermes/ : /Sign in again.*Hermes/,
    });
    await expect(renew).toBeVisible();
    await expect(row).not.toContainText(/Refresh limits|सीमाएँ फिर जाँचें|Buy credits|क्रेडिट/);
    expect(await row.evaluate((e) => e.getBoundingClientRect().left + e.scrollWidth <= innerWidth)).toBe(
      true,
    );
    const prompts = () => readFileSync(join(bare, "hermes.prompts"), "utf8");
    const before = prompts();
    const observe = async (signedInAt: number, expiresAt: number) => {
      writeFileSync(join(bare, "hermes.subscription"), JSON.stringify({ signedInAt, expiresAt }));
      await app.call("providers.detect", { id: "hermes" }, ws);
    };
    if (hindi) {
      await app.call("routines.pause", { id: routine.id }, ws);
      expect(await warnings()).toEqual([]);
    } else {
      // The same program and the same deadline can belong to another login.
      await renew.press("Enter");
      const review = page.getByRole("dialog", { name: "Before you sign in to Hermes" });
      await expect(review).toBeVisible();
      await observe(now - 36_000, now + 86_400_000);
      const [second] = await warnings();
      expect(second!.things[0]).not.toBe(notice!.things[0]);
      await expect(review).toBeHidden();
      expect(await app.call("notices.claim", { id: notice!.things[0] }, ws)).toBeNull();
      expect(await app.call("notices.claim", { id: second!.things[0] }, ws)).toEqual({ shown: true });
      expect(await app.call("notices.claim", { id: second!.things[0] }, ws)).toEqual({ shown: false });
    }
    await page.goto(`${app.url}/routines`);
    await page.waitForFunction(() => (window as unknown as { noticeReady: () => boolean }).noticeReady());
    await click(notice!);
    await expect(page).toHaveURL(/\/routines$/);
    await expect(
      page.getByText(
        hindi
          ? "यह अपडेट अब उपलब्ध नहीं है। मौजूदा काम होम पर देखें।"
          : "This update is no longer available. Check Home for current work.",
        { exact: true },
      ),
    ).toBeVisible();
    if (!hindi) {
      const [current] = await warnings();
      await click(current!);
      await expect(renew).toBeVisible();
      await observe(now - 36_000, Date.now() + 3500);
      await expect(row).toContainText("Sign in again by");
      await expect(renew).toBeHidden({ timeout: 8000 });
      expect(await warnings()).toEqual([]);
      await observe(now - 36_000, now - 1000);
      expect(await warnings()).toEqual([]);
      rmSync(join(bare, "hermes.subscription"));
      await app.call("providers.detect", { id: "hermes" }, ws);
      await expect(page.getByRole("button", { name: "More for Hermes", exact: true })).toBeVisible();
      await expect(renew).toBeHidden();
    }
    expect(prompts()).toBe(before);
  } finally {
    await app.kill();
    app.stop();
    rmSync(bare, { recursive: true, force: true });
  }
}

for (const language of ["en", "hi"] as const)
  test("first start tests only the selected OpenCode Zen model, " + language, async ({ page }, info) => {
    const home = mkdtempSync(join(tmpdir(), "chausar-zen-"));
    const bin = join(home, "bin");
    const prompts = join(home, "opencode.prompts");
    const english = language === "en";
    mkdirSync(bin);
    writeFileSync(join(bin, "opencode"), standIn(home), { mode: 0o755 });
    writeFileSync(join(home, "zen"), "yes");
    const app = await startEngine(testPort(60 + info.workerIndex), {
      ui,
      env: { HOME: home, PATH: "/usr/bin:/bin", CODEX_HOME: join(home, "codex") },
    });
    try {
      const { id: ws } = (await app.call("workspaces.create", { name: "Studio", kind: "business" })) as {
        id: string;
      };
      await page.addInitScript(
        ([host, w, l]) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: w }));
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: l }));
        },
        [new URL(app.url).host, ws, language] as const,
      );
      await page.goto(app.url + "/#token=" + app.token);
      await page
        .getByRole("button", { name: english ? "Check OpenCode models" : "OpenCode के मॉडल जाँचें" })
        .click();
      const dialog = page.getByRole("dialog");
      await expect(dialog).toContainText(
        /cannot limit them on this computer|इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता/,
      );
      expect(existsSync(join(home, "opencode.starts"))).toBe(false);
      await dialog
        .getByRole("button", { name: english ? "Agree and connect" : "ठीक है, जोड़ें", exact: true })
        .click();
      const group = page.getByRole("group", {
        name: english ? "OpenCode Zen without a key" : "बिना कुंजी के OpenCode Zen मॉडल",
      });
      await expect(group.getByRole("radio")).toHaveCount(2);
      await expect(group).not.toContainText("opencode-go/fixture");
      const model = "opencode/beam-free";
      await group.getByRole("radio", { name: model }).check();
      expect(existsSync(prompts)).toBe(false);
      await page
        .getByRole("button", { name: english ? "Test and use by default" : "जाँचें और डिफ़ॉल्ट बनाएँ" })
        .click();
      const choice = () => app.call("providers.choices", {}, ws);
      const expected = { default: { provider_id: "opencode", model } };
      await expect.poll(choice).toMatchObject(expected);
      await app.kill();
      await app.restart();
      await page.reload();
      await expect(page.locator("main").first()).toBeVisible();
      expect(await choice()).toMatchObject(expected);
      const providers = (await app.call("providers.list", {}, ws)) as P[];
      expect(providers.find((p) => p.id === "opencode")).toMatchObject({ state: "ready", works_here: false });
      await expect(
        page.getByText((english ? "Saved choice" : "सहेजा गया चुनाव") + " · OpenCode · " + model),
      ).toBeVisible();
      const access = page.getByRole("listitem").filter({ hasText: "OpenCode" }).getByRole("switch");
      await expect(access).not.toBeChecked();
      await access.click();
      await expect(dialog).toContainText("Studio");
      await dialog
        .getByRole("button", { name: english ? "Allow for this business" : "इस कारोबार के लिए अनुमति दें" })
        .click();
      await expect(page.locator("textarea[data-message]").first()).toBeVisible();
      await page.reload();
      await expect(page.locator("textarea[data-message]").first()).toBeVisible();
      expect(await choice()).toMatchObject(expected);
      expect(await app.call("conversations.list", {}, ws)).toEqual([]);
      expect(readFileSync(prompts, "utf8").trim().split("\n")).toEqual([model]);
    } finally {
      app.stop();
      rmSync(home, { recursive: true, force: true });
    }
  });

for (const language of ["en", "hi"] as const)
  test(
    "OpenCode Go masks key entry and preserves separate personal models, " + language,
    async ({ page }, info) => {
      const home = mkdtempSync(join(tmpdir(), "chausar-opencode-key-"));
      const bin = join(home, "bin");
      const starts = join(home, "opencode.starts");
      const prompts = join(home, "opencode.prompts");
      const goKey = join(home, "opencode.go");
      const startCount = () =>
        existsSync(starts) ? readFileSync(starts, "utf8").trim().split("\n").filter(Boolean).length : 0;
      const english = language === "en";
      const checkLabel = english ? "Check OpenCode models" : "OpenCode के मॉडल जाँचें";
      const agreeLabel = english ? "Agree and connect" : "ठीक है, जोड़ें";
      const cancelLabel = english ? "Cancel" : "रद्द करें";
      const zenLabel = english ? "OpenCode Zen without a key" : "बिना कुंजी के OpenCode Zen मॉडल";
      const otherLabel = english ? "Other OpenCode models" : "OpenCode के दूसरे मॉडल";
      mkdirSync(bin);
      writeFileSync(join(bin, "opencode"), standIn(home), { mode: 0o755 });
      writeFileSync(join(home, "zen"), "yes");
      const app = await startEngine(testPort(60 + info.workerIndex), {
        ui,
        env: { HOME: home, PATH: "/usr/bin:/bin", CODEX_HOME: join(home, "codex") },
      });
      try {
        const { id: ws } = (await app.call("workspaces.create", { name: "Studio", kind: "business" })) as {
          id: string;
        };
        await page.addInitScript(
          ([host, w, l]) => {
            localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: w }));
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: l }));
          },
          [new URL(app.url).host, ws, language] as const,
        );
        await page.goto(app.url + "/#token=" + app.token);

        const row = page.getByRole("listitem").filter({ hasText: "OpenCode" });
        const review = page.getByRole("dialog", {
          name: english ? "Before you connect OpenCode" : "OpenCode जोड़ने से पहले",
        });
        const models = page.getByRole("dialog", {
          name: english ? "Choose a model from OpenCode" : "OpenCode से मॉडल चुनें",
        });

        expect(startCount()).toBe(0);
        await page.getByRole("button", { name: checkLabel, exact: true }).click();
        await expect(review).toContainText(
          /cannot limit them on this computer|इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता/,
        );
        expect(startCount()).toBe(0);
        await review.getByRole("button", { name: agreeLabel, exact: true }).click();

        const zenGroup = models.getByRole("group", { name: zenLabel });
        const otherGroup = models.getByRole("group", { name: otherLabel });
        await expect(zenGroup.getByRole("radio")).toHaveCount(2);
        await expect(otherGroup.getByRole("radio")).toHaveCount(1);
        expect(startCount()).toBe(1);
        expect(existsSync(prompts)).toBe(false);
        await expect(models.locator("input:not([type='radio']), textarea")).toHaveCount(0);

        // Direct Go is a distinct provider. An invalid local value cannot make a network request.
        await models
          .getByRole("button", { name: english ? "Connect OpenCode Go with a key" : "कुंजी से OpenCode Go जोड़ें" })
          .click();
        const goDialog = page.getByRole("dialog", {
          name: english ? "Connect OpenCode Go" : "OpenCode Go जोड़ें",
          exact: true,
        });
        const key = goDialog.locator('input[type="password"]');
        await expect(key).toHaveAttribute("autocomplete", "off");
        await expect(goDialog).toContainText("opencode.ai");
        await key.fill("fictional invalid value");
        await goDialog
          .getByRole("button", { name: english ? "Test and save key" : "जाँचें और कुंजी सहेजें" })
          .click();
        await expect(goDialog.getByRole("alert")).toBeVisible();
        await expect(key).toHaveValue("");
        await expect(goDialog).not.toContainText("fictional invalid value");
        await goDialog.getByRole("button", { name: cancelLabel }).click();
        expect(startCount()).toBe(1);
        expect(existsSync(prompts)).toBe(false);
        // Simulating `opencode auth login` outside Chausar still requires another access review before rechecking.
        writeFileSync(goKey, "yes");
        await models.getByRole("button", { name: checkLabel, exact: true }).click();
        await expect(review).toContainText(
          /cannot limit them on this computer|इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता/,
        );
        expect(startCount()).toBe(1);
        await review.getByRole("button", { name: cancelLabel, exact: true }).click();
        await expect(review).toBeHidden();
        expect(startCount()).toBe(1);
        expect(existsSync(prompts)).toBe(false);

        await row.getByRole("button", { name: english ? /Choose a model/ : /मॉडल चुनें/ }).click();
        await models.getByRole("button", { name: checkLabel, exact: true }).click();
        await expect(review).toBeVisible();
        await review.getByRole("button", { name: agreeLabel, exact: true }).click();

        const addedModel = "opencode-go/added";
        await expect(otherGroup.getByRole("radio", { name: addedModel })).toBeVisible();
        await expect(zenGroup.getByRole("radio")).toHaveCount(2);
        await expect(zenGroup).not.toContainText(addedModel);
        expect(startCount()).toBe(2);
        expect(existsSync(prompts)).toBe(false);

        // Selecting the newly advertised Go model tests only that model and keeps business access off.
        await otherGroup.getByRole("radio", { name: addedModel }).check();
        await models
          .getByRole("button", { name: english ? "Test and use by default" : "जाँचें और डिफ़ॉल्ट बनाएँ" })
          .click();
        const choice = () => app.call("providers.choices", {}, ws);
        await expect.poll(choice).toMatchObject({ default: { provider_id: "opencode", model: addedModel } });
        expect(readFileSync(prompts, "utf8").trim().split("\n")).toEqual([addedModel]);
        const providers = (await app.call("providers.list", {}, ws)) as P[];
        expect(providers.find((p) => p.id === "opencode")).toMatchObject({
          state: "ready",
          works_here: false,
        });

        // Simulating `opencode auth logout opencode-go` drops the Go model after another review without a new test prompt.
        await expect(models).toBeHidden();
        await page.getByRole("button", { name: english ? "AI settings" : "AI सेटिंग", exact: true }).click();
        await expect(row.getByRole("switch")).not.toBeChecked();
        await expect(page.getByRole("combobox").filter({ hasText: addedModel })).toBeVisible();
        rmSync(goKey);
        await row.getByRole("button", { name: english ? /Choose a model/ : /मॉडल चुनें/ }).click();
        await models.getByRole("button", { name: checkLabel, exact: true }).click();
        await expect(review).toBeVisible();
        await review.getByRole("button", { name: agreeLabel, exact: true }).click();
        await expect(otherGroup.getByRole("radio")).toHaveCount(1);
        await expect(otherGroup).not.toContainText(addedModel);
        await expect(zenGroup.getByRole("radio")).toHaveCount(2);
        expect(readFileSync(prompts, "utf8").trim().split("\n")).toEqual([addedModel]);
      } finally {
        app.stop();
        rmSync(home, { recursive: true, force: true });
      }
    },
  );
