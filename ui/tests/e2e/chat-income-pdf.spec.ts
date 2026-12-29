/**
 * Simulate only the Codex app server. Never give it the file id, extracted text or a path
 * to the fixture. It must use the attachment from its first turn and Chausar's real MCP
 * endpoint. This tests the handoff, not how well an independent model would advise someone.
 */
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { File, Message, Provider, ReadOut, RunCall } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { startEngine } from "./engine";
import { testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const request = "Read my CV. How could I earn more using my skills?";
const correction = "I am keeping my job. International freelance projects only. Let's plan first.";
const question = "Do you want to change roles or keep your job and earn on the side?";
const plan = "Let's agree on hours and a monthly target before looking for clients.";

// The stand-in can use a single read. It has no simulated fallback for a bad id,
// a rejected tool, an unrelated file or a PDF that didn't actually yield text.
const codex =
  `#!${process.execPath}
` +
  String.raw`
const input = require("node:readline").createInterface({ input: process.stdin });
const say = m => process.stdout.write(JSON.stringify(m) + "\n");
let mcp, serial = 0;
async function check(text) {
  if (text.includes(${JSON.stringify(correction)})) return ${JSON.stringify(plan)};
  if (!text.includes(${JSON.stringify(request)})) return "ready";
  const commands = [...text.matchAll(/\b(documents_text) (\{"file_id":"file_[0-9a-f]{32}"\})/gi)];
  if (commands.length !== 1) return "Missing or ambiguous document reference.";
  const [, name, args] = commands[0];
  if (!mcp || !mcp.url.startsWith("http://127.0.0.1:")) return "No local document reader.";
  const response = await fetch(mcp.url, {
    method: "POST", redirect: "error",
    headers: { ...mcp.http_headers, "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
      params: { name, arguments: JSON.parse(args) } })
  });
  const result = (await response.json()).result;
  const report = result?.content?.[0]?.text ?? "";
  if (result?.isError || !report.includes("Cedar") || !report.includes("valuation")) return "Cannot read the CV.";
  return ${JSON.stringify(question)};
}
(async () => {
  for await (const line of input) {
    if (!line.trim()) continue;
    const m = JSON.parse(line);
    if (m.id === undefined) continue;
    const ok = result => say({ id: m.id, result });
    const p = m.params ?? {};
    switch (m.method) {
      case "initialize": ok({ userAgent: "chausar/0.178.0 (Mac OS)" }); break;
      case "config/read": ok({ config: { cli_auth_credentials_store: "file" } }); break;
      case "account/read": ok({ account: { type: "chatgpt", email: "ira@example.test", planType: "plus" }, requiresOpenaiAuth: true }); break;
      case "model/list": ok({ data: [{ id: "local-model", model: "local-model", displayName: "Local model", isDefault: true, hidden: false, supportedReasoningEfforts: [], defaultReasoningEffort: "medium", inputModalities: ["text"] }], nextCursor: null }); break;
      case "thread/start":
      case "thread/resume":
        mcp = p.config?.mcp_servers?.chausar;
        ok({ thread: { id: "t1" }, model: "local-model", activePermissionProfile: { id: p.config?.default_permissions || "chausar" } });
        break;
      case "turn/start": {
        const id = "turn-" + (++serial);
        ok({ turn: { id, status: "inProgress" } });
        const text = await check(p.input.map(x => x.text || "").join("\n"));
        const note = (method, params) => say({ method, params: { threadId: "t1", turnId: id, ...params } });
        const item = { type: "agentMessage", id: "reply-" + id, text, phase: null };
        note("item/agentMessage/delta", { itemId: item.id, delta: text });
        note("item/completed", { item });
        note("turn/completed", { turn: { id, status: "completed", error: null } });
        break;
      }
      case "thread/unsubscribe": ok({ status: "unsubscribed" }); break;
      default: ok({});
    }
  }
})();
`;

test("ordinary chat hands a PDF to Codex on the first read and preserves the owner's correction", async ({
  page,
}, info) => {
  test.setTimeout(60_000);
  const bare = mkdtempSync(join(tmpdir(), "chausar-cv-"));
  const bin = join(bare, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "codex"), codex, { mode: 0o755 });
  const app = await startEngine(testPort(85 + info.workerIndex), {
    ui,
    env: { HOME: bare, PATH: bin + ":/usr/bin:/bin", SHELL: "/bin/sh", CODEX_HOME: join(bare, "codex") },
  }).catch((error) => {
    rmSync(bare, { recursive: true, force: true });
    throw error;
  });
  try {
    const { id: ws } = (await app.call("workspaces.create", { name: "Ira", kind: "business" })) as {
      id: string;
    };
    await app.call("providers.connect", { id: "codex" }, ws);
    await expect
      .poll(
        async () =>
          ((await app.call("providers.list", {}, ws)) as Provider[]).find((p) => p.id === "codex")?.state,
      )
      .toBe("ready");
    await app.call("providers.set_default", { id: "codex" }, ws);
    const file = (await app.call(
      "documents.make",
      {
        path: "Samples/Analyst.pdf",
        format: "pdf",
        content: "# Ira Rao\n\nCedar Capital, analyst. Built valuation models for eight acquisitions.",
      },
      ws,
    )) as File;
    const bytes = (await app.call("files.read", { id: file.id, encoding: "base64" }, ws)) as ReadOut;
    const pdf = Buffer.from(bytes.base64!, "base64");
    expect(pdf.subarray(0, 5).toString()).toBe("%PDF-");
    const host = new URL(app.url).host;
    await page.route(/.*/, (route) => {
      const origin = new URL(route.request().url()).origin;
      if (origin === "http://tauri.localhost") return route.fallback();
      return origin === app.url ? route.continue() : route.abort();
    });
    await page.routeWebSocket(
      (url) => url.host !== host,
      (socket) => socket.close(),
    );
    await page.addInitScript(
      ([server, id]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [server]: id }));
        sessionStorage.setItem("chausar.window-workspace." + server, id);
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "en", lookedAround: [id] }));
      },
      [host, ws] as const,
    );
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(app.url + "/#token=" + app.token);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(app.url + "/chat/new");
    const upload = page.waitForEvent("filechooser");
    await page.getByRole("button", { name: "Attach files", exact: true }).click();
    const name = "Ira Rao CV.pdf";
    await (await upload).setFiles({ name, mimeType: "application/pdf", buffer: pdf });
    const box = page.locator("textarea[data-message]").last();
    const send = async (text: string) => {
      await box.fill(text);
      await page.getByRole("button", { name: "Send", exact: true }).click();
    };
    await send(request);
    const agents = page.getByRole("article", { name: "Chausar said" });
    await expect(agents.last()).toContainText(question, { timeout: 15000 });
    const path = new URL(page.url()).pathname;
    const conversation_id = path.split("/").at(-1);
    const history = async () => (await app.call("messages.list", { conversation_id }, ws)) as Message[];
    const uploaded = (await app.call("files.get", { path: "Attachments/" + name }, ws)) as File;
    expect(uploaded.id).not.toBe(file.id);
    expect(uploaded.sha256).toBe(file.sha256);
    await send(correction);
    await expect(agents.last()).toContainText(plan);
    await expect
      .poll(
        async () =>
          (await history()).filter((m) => m.sender.kind === "agent" && m.state === "complete").length,
      )
      .toBe(2);
    const before = await history();
    // A provider can read through the real MCP endpoint without mirroring that event
    // in its presentation stream. Verify the engine's journal of executed operations.
    const runs = [...new Set(before.flatMap((m) => (m.run_id ? [m.run_id] : [])))];
    expect(runs).toHaveLength(2);
    const calls = async () =>
      (await Promise.all(runs.map((id) => app.call("runs.calls", { id }, ws) as Promise<RunCall[]>))).flat();
    const recorded = await calls();
    expect(recorded).toMatchObject([
      { name: "documents.text", state: "done", input: { file_id: uploaded.id } },
    ]);
    expect(before.flatMap((m) => m.parts).filter((p) => p.type === "card" && p.kind === "approval")).toEqual(
      [],
    );
    await page.screenshot({ path: info.outputPath("pdf-conversation.png") });
    await app.kill();
    await app.restart();
    await page.goto(app.url + path);
    await expect(agents.first()).toContainText(question);
    await expect(agents.last()).toContainText(plan);
    await expect(page.getByText(correction, { exact: true })).toBeVisible();
    expect(await history()).toEqual(before);
    expect(await calls()).toEqual(recorded);

    // Reopening the same chat in the desktop shell must not read the CV a second time.
    await desktopComputers(page, app, ws, []);
    await page.goto("http://tauri.localhost" + path);
    const nav = page.getByRole("navigation", { name: "Main", exact: true });
    await expect(nav.getByRole("link", { name: "Today", exact: true })).toBeVisible();
    await expect(page.getByText(name, { exact: true })).toBeVisible();
    await expect(page.getByText(correction, { exact: true })).toBeVisible();
    await expect(agents.last()).toContainText(plan);
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: info.outputPath("owner-cv.png") });
    expect(await history()).toEqual(before);
    expect(await calls()).toEqual(recorded);
  } finally {
    await app.kill();
    app.stop();
    rmSync(bare, { recursive: true, force: true });
  }
});
