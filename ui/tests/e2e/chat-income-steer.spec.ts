import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { Input, MessageSend, OpName, Output } from "../../src/contracts";
import { startEngine } from "./engine";
import { income, installIncomeCodex } from "./income-codex";
import { closeLocal, listenLocal, testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;

// Exercise the real browser's compensation-link guard. Hold the GET until the
// owner has seen both plans so a second turn can never pass for a correction.
async function salaryPage(port: number) {
  const gate = Promise.withResolvers<void>();
  const requests: string[] = [];
  const site = createServer(async (req, res) => {
    if (req.url === "/favicon.ico") return res.writeHead(204).end();
    requests.push(req.method + " " + req.url);
    res.setHeader("content-type", "text/html; charset=utf-8");
    if (req.url === "/listings") {
      res.end(`<!doctype html><h1>Open roles</h1>
        <a href="/finance">Finance analyst · Salary ₹80,000 per month</a>
        <script>document.addEventListener("click", e => {
          e.preventDefault(); location.href = "/clicked";
        })</script>`);
    } else if (req.url === "/finance") {
      await gate.promise;
      res.end("<!doctype html><h1>Full-time finance analyst</h1>");
    } else res.writeHead(404).end();
  });
  const origin = "http://127.0.0.1:" + (await listenLocal(site, port));
  return { origin, requests, release: gate.resolve, stop: () => closeLocal(site) };
}

test("the owner corrects CV research in flight and chooses a draft only after seeing the plan", async ({
  page,
}, info) => {
  test.skip(process.platform === "win32", "Uses a Unix Codex stand-in");
  test.setTimeout(90_000);
  const site = await salaryPage(testPort(100 + info.workerIndex));
  const home = mkdtempSync(join(tmpdir(), "chausar-income-"));
  const observed = installIncomeCodex(home, site.origin + "/listings");
  const app = await startEngine(testPort(110 + info.workerIndex), {
    ui,
    env: { HOME: home, PATH: home + ":/usr/bin:/bin", SHELL: "/bin/sh" },
  }).catch(async (error) => {
    await site.stop();
    rmSync(home, { recursive: true, force: true });
    throw error;
  });
  try {
    const { id: ws } = (await app.call("workspaces.create", { name: "Ira", kind: "business" })) as {
      id: string;
    };
    const call = <N extends OpName>(op: N, input?: Input<N>) => app.call(op, input, ws) as Promise<Output<N>>;
    await call("providers.connect", { id: "codex" });
    await expect
      .poll(async () => (await call("providers.list")).find((p) => p.id === "codex")?.state)
      .toBe("ready");
    await call("providers.set_default", { id: "codex" });
    const source = await call("documents.make", {
      path: "Samples/Analyst.pdf",
      format: "pdf",
      content: "# Ira Rao\n\nCedar Capital, analyst. Built valuation models for eight acquisitions.",
    });
    const pdf = await call("files.read", { id: source.id, encoding: "base64" });
    const sent: MessageSend[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        const frame = JSON.parse(String(payload));
        if (frame.op === "messages.send") sent.push(frame.input);
      }),
    );
    const host = new URL(app.url).host;
    await page.route(/.*/, (route) =>
      new URL(route.request().url()).origin === app.url ? route.continue() : route.abort(),
    );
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
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(app.url + "/#token=" + app.token);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(app.url + "/chat/new");
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const box = page.locator("textarea[data-message]").last();
    const send = async (text: string) => {
      await box.fill(text);
      await button("Send").click();
    };
    const upload = page.waitForEvent("filechooser");
    await button("Attach files").click();
    const name = "Ira Rao CV.pdf";
    const buffer = Buffer.from(pdf.base64!, "base64");
    expect(buffer.subarray(0, 5).toString()).toBe("%PDF-");
    await (await upload).setFiles({ name, mimeType: "application/pdf", buffer });
    await send(income.request);
    const replies = page.getByRole("article", { name: "Chausar said" });
    const owners = page.getByRole("article", { name: "You said" });
    await expect(replies.first()).toContainText(income.initial, { timeout: 15_000 });
    const path = new URL(page.url()).pathname;
    const chat = { conversation_id: path.split("/").at(-1)! };
    const history = async () => (await call("messages.list", chat)).reverse();
    const runs = () => call("runs.list", chat);
    const expectNoPendingOrExternalWork = async () => {
      expect(await call("approvals.list")).toEqual([]);
      expect(await call("receipts.list")).toEqual([]);
      expect(await call("messages.queue", chat)).toEqual([]);
      expect(
        (await history()).flatMap((m) => m.parts).filter((p) => p.type === "card" && p.kind === "approval"),
      ).toEqual([]);
    };
    const uploaded = await call("files.get", { path: "Attachments/" + name });
    expect(uploaded.id).not.toBe(source.id);
    expect(uploaded.sha256).toBe(source.sha256);
    const research = (await runs())[0]!;
    const journal = () => call("runs.calls", { id: research.id });
    const expectedRequests = ["GET /listings", "GET /finance"];
    await expect.poll(() => site.requests.length, { timeout: 15_000 }).toBeGreaterThanOrEqual(2);
    expect(site.requests).toEqual(expectedRequests);
    const inFlight = await journal();
    expect(inFlight).toMatchObject([
      {
        name: "documents.text",
        state: "done",
        input: { file_id: uploaded.id },
        output: { kind: "pdf", text: expect.stringContaining("valuation models for eight acquisitions") },
      },
      { name: "browser.open", state: "done" },
      { name: "browser.snapshot", state: "done" },
      { name: "browser.click", state: "started" },
    ]);
    await expectNoPendingOrExternalWork();
    await box.fill(income.correction);
    await expect(button("Now")).toBeVisible();
    await button("Send").click();
    await expect(owners.last()).toContainText(income.correction);
    await expect(replies.nth(1)).toContainText(income.revised);
    await expect(replies.first()).toContainText(income.initial);
    const correction = observed();
    const [first] = correction;
    expect(first.text).toContain(income.request);
    expect(first.text).toContain(uploaded.id);
    expect(first.text).not.toContain(income.correction);
    expect(correction).toEqual([
      { method: "turn/start", text: first.text, threadId: expect.any(String), turnId: expect.any(String) },
      {
        method: "turn/steer",
        threadId: first.threadId,
        expectedTurnId: first.turnId,
        input: [{ type: "text", text: income.correction, text_elements: [] }],
      },
    ]);
    expect(await runs()).toMatchObject([{ id: research.id, state: "working", turn: 1 }]);
    expect(await journal()).toEqual(inFlight);
    const steps = (await history())[1]!.parts.filter((p) => p.type === "tool");
    expect(steps).toHaveLength(inFlight.length);
    expect(steps.at(-1)).toMatchObject({ name: "browser.click", state: "running" });
    site.release();
    await expect(replies.nth(1)).toContainText(income.plan);
    await expect.poll(async () => (await runs())[0]?.state).toBe("done");
    const before = await history();
    expect(before.map((m) => m.sender.kind)).toEqual(["owner", "agent", "owner", "agent"]);
    for (const message of before) expect(message).toMatchObject({ run_id: research.id, state: "complete" });
    expect(before[0]!.parts.filter((p) => p.type === "file")).toMatchObject([
      { file_id: uploaded.id, sha256: uploaded.sha256, version: uploaded.version },
    ]);
    expect(
      before.map((m) => m.parts.filter((p) => p.type === "plan").map((p) => p.steps.map((s) => s.text))),
    ).toEqual([[], [[income.initial]], [], [[income.revised]]]);
    const recorded = await journal();
    // The tool settles on the pre-correction message, even though its result
    // reached the provider after the new plan. It must never migrate or repeat.
    expect(before[1]!.parts.filter((p) => p.type === "tool").map((p) => [p.call, p.name, p.state])).toEqual(
      steps.map((p, i) => [p.call, inFlight[i]!.name, "done"]),
    );
    expect(before[3]!.parts.filter((p) => p.type === "tool")).toEqual([]);
    expect(recorded.slice(0, 3)).toEqual(inFlight.slice(0, 3));
    expect(recorded.slice(3)).toMatchObject([
      {
        id: inFlight[3]!.id,
        name: "browser.click",
        state: "done",
        effect: "act",
        output: { url: site.origin + "/finance", note: expect.stringContaining("read-only") },
      },
    ]);
    expect((await call("files.list")).map((f) => f.path)).not.toContain(income.path);
    await expectNoPendingOrExternalWork();

    await send(income.choice);
    await expect(replies.last()).toContainText(income.saved);
    await expect.poll(async () => (await runs()).map((r) => r.state)).toEqual(["done", "done"]);
    const draft = (await runs())[0]!;
    const writes = () => call("runs.calls", { id: draft.id });
    const saved = await writes();
    expect(saved).toMatchObject([
      {
        name: "files.write",
        state: "done",
        effect: "write",
        input: { path: income.path, text: income.offer, attach_to_reply: true },
      },
    ]);
    const messages = await history();
    expect(messages).toHaveLength(6);
    expect(messages.slice(0, 4)).toEqual(before);
    const turns = observed();
    expect(turns).toEqual([
      ...correction,
      {
        method: "turn/start",
        threadId: first.threadId,
        turnId: expect.any(String),
        text: expect.stringContaining(income.choice),
      },
    ]);
    expect(turns[2].turnId).not.toBe(first.turnId);
    await expectNoPendingOrExternalWork();
    await page.goto("about:blank");
    await app.kill();
    await app.restart();
    await page.goto(app.url + path);
    await expect(replies.first()).toContainText(income.initial);
    await expect(owners.nth(1)).toContainText(income.correction);
    await expect(replies.nth(1)).toContainText(income.revised);
    await expect(replies.nth(1)).toContainText(income.plan);
    await expect(owners.last()).toContainText(income.choice);
    await expect(replies.last()).toContainText(income.saved);
    await replies
      .first()
      .getByRole("button", { name: /4 tool calls/ })
      .click();
    const activity = replies.first().getByRole("list", { name: "Tool activity" });
    await expect(activity.getByRole("listitem")).toHaveCount(4);
    await replies
      .last()
      .getByRole("button", { name: /Offer\.txt.*Version 1/ })
      .click();
    await expect(page.getByRole("dialog", { name: income.path })).toContainText(income.offer);
    expect(await call("files.read", { path: income.path })).toMatchObject({
      file: { version: 1, by: "agent:" + draft.agent_id },
      text: income.offer,
    });
    // With "Now" as the default the client lets the server resolve delivery.
    // Count all attempts, even ones a request ID would deduplicate.
    expect(sent).toMatchObject([
      { text: income.request, files: [uploaded.id] },
      { text: income.correction, mode: "auto" },
      { text: income.choice },
    ]);
    expect(observed()).toEqual(turns);
    expect(await runs()).toMatchObject([
      { id: draft.id, state: "done", turn: 1 },
      { id: research.id, state: "done", turn: 1, plan: [{ text: income.revised }] },
    ]);
    expect(await history()).toEqual(messages);
    expect(await journal()).toEqual(recorded);
    expect(await writes()).toEqual(saved);
    expect(site.requests).toEqual(expectedRequests);
    await expectNoPendingOrExternalWork();
  } finally {
    site.release();
    await app.kill();
    app.stop();
    await site.stop();
    rmSync(home, { recursive: true, force: true });
  }
});
