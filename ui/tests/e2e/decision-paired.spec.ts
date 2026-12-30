import { createServer } from "node:http";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { chromium, type Locator, type Page } from "@playwright/test";
import type {
  Agent,
  Approval,
  ChatHandoff,
  Conversation,
  Message,
  NoticesNow,
  Pairing,
  Tab,
  Terminal,
} from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";
import { caller } from "./seed";

test.use({ trace: "off", viewport: { width: 360, height: 760 } });
test.setTimeout(60_000);

const previous = process.env.CHAUSAR_CHROME;
test.beforeAll(() => {
  const executable = chromium.executablePath();
  if (!existsSync(executable)) throw new Error("Install local Playwright Chromium first.");
  process.env.CHAUSAR_CHROME = executable;
});
test.afterAll(() => {
  if (previous === undefined) delete process.env.CHAUSAR_CHROME;
  else process.env.CHAUSAR_CHROME = previous;
});

type Alert = { title: string; body: string; closed: boolean; onclick?: () => void };
type Phone = Window & { localAlerts: Alert[] };
async function clickNotice(page: Page, index = 0) {
  await expect
    .poll(() => page.evaluate(() => (window as unknown as Phone).localAlerts.length))
    .toBeGreaterThan(index);
  return page.evaluate((n) => {
    const alert = (window as unknown as Phone).localAlerts[n]!;
    alert.onclick!();
    return { title: alert.title, body: alert.body };
  }, index);
}

async function shop(app: Stage, page: Page, language: "en" | "hi") {
  const ws = await app.workspace("Kesar samples");
  const call = (op: string, input: object = {}) => app.call(op, input, ws);
  await call("briefings.settings_save", {
    morning: false,
    morning_at: "08:00",
    evening: false,
    evening_at: "18:00",
    quiet_from: "00:00",
    quiet_to: "00:00",
  });
  const agent = (await call("agents.lead")) as Agent;
  await call("agents.update", { id: agent.id, autonomy: "suggest", notify: "needs_you" });
  const chat = (await call("conversations.create", {
    title: "Saffron delivery",
    agent_ids: [agent.id],
  })) as Conversation;
  const thread = { conversation_id: chat.id };
  const path = "/chat/" + chat.id;
  const ask = async (name: string, input: Record<string, unknown>) => {
    const when = "Check the delivery for the sample shop";
    app.ai.turns = [{ when, steps: [() => ({ tool: { name, input } }), () => ({ text: "Waiting." })] }];
    await call("messages.send", { ...thread, text: when });
  };
  const { code } = (await app.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Sample shop phone" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const paired = caller(app.url, ok.token);
  expect(await paired("people.me", {}, ws)).toMatchObject({ role: "owner" });
  await page.addInitScript(
    ({ ws, language }) => {
      sessionStorage.setItem("chausar.window-workspace." + location.host, ws);
      localStorage.setItem(
        "chausar.prefs",
        JSON.stringify({ language, desktopNotices: true, noticePreviews: false }),
      );
      const localAlerts: Alert[] = [];
      Object.assign(window, {
        localAlerts,
        Notification: class {
          static permission = "granted";
          closed = false;
          body: string;
          constructor(
            public title: string,
            options: NotificationOptions,
          ) {
            this.body = options.body ?? "";
            localAlerts.push(this);
          }
          close() {
            this.closed = true;
          }
        },
      });
      document.hasFocus = () => false;
    },
    { ws, language },
  );
  // Wait for the initial empty snapshot. Already open work must never be
  // replayed as new just because a screen signed in.
  const ready = Promise.withResolvers<void>();
  page.on("websocket", (socket) => {
    const tabs = new Set<number>();
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "browser.tabs" && frame.workspace === ws) tabs.add(frame.id);
    });
    socket.on("framereceived", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (tabs.has(frame.id) && frame.ok) ready.resolve();
    });
  });
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await ready.promise;
  await page.evaluate(
    () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
  );
  const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
  return { ws, call, paired, agent, path, thread, ask, pending };
}

function setDeadline(app: Stage, id: string, until: number) {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    expect(
      db.prepare("UPDATE approvals SET expires_at=? WHERE id=? AND state='pending'").run(until, id).changes,
    ).toBe(1);
  } finally {
    db.close();
  }
}

async function fits(card: Locator) {
  await expect(card).toBeVisible();
  expect(
    await card.evaluate(
      (el) => el.scrollWidth <= el.clientWidth + 1 && el.getBoundingClientRect().right <= innerWidth + 1,
    ),
  ).toBe(true);
}

test("a paired Hindi answer and an overlapping desktop choice converge on one saved answer", async ({
  app,
  page,
  browser,
}) => {
  const desk = await browser.newPage();
  const release = Promise.withResolvers<void>();
  const attempted: string[] = [];
  try {
    await desk.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage(async (raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "messages.answer") {
          attempted.push(frame.input.answer);
          await release.promise;
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (!attempted.length || (!frame.event && !frame.signal)) socket.send(raw);
      });
    });
    const { ask, call, ws, path, thread } = await shop(app, page, "hi");
    const question = "क्या पैक करें?";
    await ask("messages.ask", {
      question,
      multiple: true,
      options: ["चाय", "दूध", "चीनी"],
      person_only: true,
    });
    expect(await clickNotice(page)).toEqual({ title: "Chausar", body: "अपडेट देखने के लिए Chausar खोलें।" });
    await expect(page).toHaveURL(app.url + path);
    await app.open(desk, path, ws);
    const card = (screen: Page) => screen.getByRole("region", { name: question, exact: true });
    await fits(card(page));
    await expect(card(page)).toContainText("मंज़ूरी नहीं मिलती");
    await expect(card(desk)).toContainText("Chausar (agent)");
    await card(page).getByRole("checkbox", { name: "चाय" }).check();
    await card(page).getByRole("checkbox", { name: "चीनी" }).check();
    await card(page).getByRole("textbox").fill("दो डिब्बे");
    await card(desk).getByRole("textbox").fill("Milk only");
    await card(desk).getByRole("button", { name: "Answer", exact: true }).click();
    await expect.poll(() => attempted).toEqual(["Milk only"]);
    await card(page).getByRole("button", { name: "जवाब दें", exact: true }).click();
    const answer = "चाय, चीनी, दो डिब्बे";
    await expect(card(page)).toContainText(answer);
    release.resolve();
    await expect(card(desk)).toContainText(answer);
    await page.reload();
    await expect(card(page)).toContainText(answer);
    await expect(card(page).getByRole("button")).toHaveCount(0);
    const parts = ((await call("messages.list", thread)) as Message[]).flatMap((m) => m.parts);
    expect(parts.filter((p) => p.type === "question")).toMatchObject([{ answer }]);
    expect(attempted).toEqual(["Milk only"]);
  } finally {
    release.resolve();
    await desk.close();
  }
});

test("a paired file approval loses its acknowledgement, reconnects and defeats a stale desktop refusal", async ({
  app,
  page,
  browser,
}) => {
  const desk = await browser.newPage();
  const release = Promise.withResolvers<void>();
  let hold = false;
  const attempts: unknown[] = [];
  let dropped = false;
  try {
    await desk.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage(async (raw) => {
        if (JSON.parse(String(raw)).op === "approvals.answer") {
          hold = true;
          await release.promise;
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (!hold || (!frame.event && !frame.signal)) socket.send(raw);
      });
    });
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      let lose: number | undefined;
      socket.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "approvals.answer") {
          attempts.push(frame.input);
          if (!dropped) lose = frame.id;
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (lose !== undefined && frame.id === lose && frame.ok) {
          dropped = true;
          void socket.close();
        } else socket.send(raw);
      });
    });
    const { ask, call, ws, path, pending } = await shop(app, page, "en");
    const file = {
      path: "orders/packing-list-for-wednesday-morning-collection.txt",
      text: "12 sample boxes",
    };
    await ask("files.write", file);
    await expect.poll(pending).toHaveLength(1);
    const [request] = await pending();
    expect(await clickNotice(page)).toEqual({ title: "Chausar", body: "Open Chausar to see the update." });
    await expect(page).toHaveURL(app.url + "/approvals?panel=approval:" + request!.id);
    await app.open(desk, path, ws);
    const card = page.getByRole("article", { name: /packing-list/ }).last();
    await fits(card);
    await expect(card).toContainText(file.text);
    await expect(card).toContainText(file.path);
    await expect(card).toContainText("this file change once");
    const chatCard = desk.getByRole("article", { name: /packing-list/ });
    await chatCard.getByRole("button", { name: "No", exact: true }).click();
    await expect.poll(() => hold).toBe(true);
    await card.getByRole("button", { name: "Yes, do it", exact: true }).click();
    await expect.poll(() => dropped).toBe(true);
    release.resolve();
    await expect(chatCard).toContainText("Done");
    await expect(card).toContainText("Done");
    await page.reload();
    await expect(card).toContainText("Done");
    expect(attempts).toEqual([
      { id: request!.id, approve: true, remember: "no", seen: request!.facts.bound },
    ]);
    expect(await call("files.read", { path: file.path })).toMatchObject({ text: file.text });
    expect(await call("permissions.list")).toEqual([]);
  } finally {
    release.resolve();
    await desk.close();
  }
});

test("a fast phone clock cannot expire a live command or turn approval into a standing rule", async ({
  app,
  page,
}) => {
  const { ask, call, path, pending } = await shop(app, page, "hi");
  await call("files.write", { path: "sales/sample.txt", text: "Sample" });
  const command = "printf 'checked samples'";
  await ask("terminals.run", { command, cwd: "sales" });
  await expect.poll(pending).toMatchObject([{ tool: "terminals.run" }]);
  const [request] = await pending();
  await page.clock.setFixedTime(new Date(request!.expires_at + 60_000));
  await page.goto(app.url + path);
  const card = page.getByRole("article", { name: /checked samples/ });
  await fits(card);
  await expect(card).toContainText(command);
  await expect(card).toContainText("sales");
  await expect(card).toContainText("Chausar (एजेंट)");
  await expect(card).toContainText("चैट बंद करने के बाद भी");
  await expect(card).toContainText("नेटवर्क पर कोई पहुँच नहीं");
  await expect(card).toContainText("कोई भी फ़ाइल बदली तो कमांड शुरू नहीं होगी");
  const runs = () => call("terminals.list", { all: true }) as Promise<Terminal[]>;
  expect(await runs()).toEqual([]);
  await card.getByRole("button", { name: "एक बार चलाएँ", exact: true }).click();
  await expect.poll(() => call("approvals.get", { id: request!.id })).toMatchObject({ state: "done" });
  await expect.poll(runs).toMatchObject([{ command, cwd: "sales", state: "exited", exit_code: 0 }]);
  expect(await call("terminals.logs", { id: (await runs())[0]!.id })).toContain("checked samples");
  await page.reload();
  await expect(card).toContainText("कमांड शुरू हुई");
  await expect(card.getByRole("button", { name: "एक बार चलाएँ" })).toHaveCount(0);
  const output = card.getByRole("link", { name: "कमांड का नतीजा देखें" });
  await expect(output).toHaveAttribute("href", "/files?terminal=" + (await runs())[0]!.id);
  await output.click();
  await expect(page).toHaveURL(app.url + "/files?terminal=" + (await runs())[0]!.id);
  expect(await runs()).toHaveLength(1);
  expect(await call("permissions.list")).toEqual([]);
});

test("the server deadline closes an old notice and a missed desktop card before the worker wakes", async ({
  app,
  page,
  browser,
}) => {
  const desk = await browser.newPage();
  try {
    const { ask, call, ws, path, pending, paired } = await shop(app, page, "en");
    const file = { path: "deadline.txt", text: "Unapproved" };
    await ask("files.write", file);
    await expect.poll(pending).toHaveLength(1);
    const [a] = await pending();
    await app.open(desk, path, ws);
    const card = (screen: Page) => screen.getByRole("article", { name: /deadline\.txt/ });
    const stale = card(desk).getByRole("button", { name: "Yes, do it", exact: true });
    await expect(stale).toBeEnabled();
    await expect.poll(() => page.evaluate(() => (window as unknown as Phone).localAlerts.length)).toBe(1);
    const before = page.url();
    // Only advance this fixture's cutoff. The real expiry job is still
    // scheduled for later and neither screen gets a synthetic event.
    setDeadline(app, a!.id, Date.now() - 1);
    expect(await pending()).toEqual([]);
    expect(((await call("notices.list")) as NoticesNow).list.some((n) => n.things.includes(a!.id))).toBe(
      false,
    );
    expect(await paired("approvals.get", { id: a!.id }, ws)).toMatchObject({ state: "expired" });
    await clickNotice(page);
    await expect(page.getByText(/^This update is no longer available\./)).toBeVisible();
    expect(page.url()).toBe(before);
    await stale.evaluate((button: HTMLButtonElement) => button.click());
    await expect(card(desk)).toContainText("This request expired");
    await page.goto(app.url + path);
    await expect(card(page)).toContainText("This request expired");
    await expect(card(page).getByRole("button", { name: "Yes, do it" })).toHaveCount(0);
    await expect(
      paired("approvals.answer", { id: a!.id, approve: true, seen: a!.facts.bound }, ws),
    ).rejects.toThrow(/too old/);
    await expect(call("files.read", { path: file.path })).rejects.toThrow();
    expect(await call("permissions.list")).toEqual([]);
  } finally {
    await desk.close();
  }
});

test("a private handoff notice opens the paired chat, with control and hand-back only on the host", async ({
  app,
  page,
  browser,
}) => {
  const desk = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const site = createServer((_req, res) => {
    res.setHeader("content-type", "text/html");
    res.end("<title>Hidden sample page</title><p>Local order</p>");
  });
  const port = await listenLocal(site, 0);
  try {
    const { ask, call, ws, path, thread, paired, agent } = await shop(app, page, "hi");
    await call("agents.update", { id: agent.id, autonomy: "prepare" });
    const { id: tab } = (await call("browser.open", {
      url: "http://127.0.0.1:" + port + "/private-route",
    })) as Tab;
    await ask("browser.ask_person", { tab, reason: "Hidden sample reason" });
    const requests = () => call("browser.chat_handoffs", thread) as Promise<ChatHandoff[]>;
    await expect.poll(requests).toMatchObject([{ tab, state: "asked", live: true }]);
    const { request } = (await requests())[0]!;
    const input = { tab, handoff: { ...thread, request } };
    expect(await clickNotice(page)).toEqual({ title: "Chausar", body: "अपडेट देखने के लिए Chausar खोलें।" });
    await expect(page).toHaveURL(app.url + path);
    const remote = page.getByRole("region", { name: "ब्राउज़र का नियंत्रण", exact: true });
    await fits(remote);
    await expect(remote).toContainText("Chausar (एजेंट)");
    await expect(remote).toContainText("निजी जानकारी चैट में न लिखें");
    await expect(remote).not.toContainText(/Hidden sample|private-route|127\.0\.0\.1/);
    await expect(remote.getByRole("button")).toHaveCount(0);
    await expect(paired("browser.take", input, ws)).rejects.toThrow(/Only the owner/);
    await app.open(desk, path, ws);
    const local = desk.getByRole("region", { name: "Browser handoff", exact: true });
    await expect(local).toContainText("Private tab request");
    await local.getByRole("button", { name: "Take over and open tab" }).click();
    await expect.poll(requests).toMatchObject([{ tab, request, state: "person" }]);
    await expect(remote).toContainText("वहीं से टैब वापस सौंपें");
    await page.reload();
    await expect(remote).toContainText("वहीं से टैब वापस सौंपें");
    await expect(remote.getByRole("button")).toHaveCount(0);
    await expect(paired("browser.hand_back", input, ws)).rejects.toThrow(/Only the owner/);
    await desk.getByRole("button", { name: "Close panel", exact: true }).click();
    await local.getByRole("button", { name: "Hand back", exact: true }).click();
    await expect.poll(requests).toEqual([]);
    await expect(remote).toHaveCount(0);
    await expect(call("browser.take", input)).rejects.toThrow(/no longer current/);
    expect(await call("browser.tab", { tab })).toMatchObject({ state: "agent", url: "about:blank" });
  } finally {
    await desk.close();
    await closeLocal(site);
  }
});

test("an unattended card rechecks its own cutoff without an event or a second click", async ({
  app,
  page,
}) => {
  const { ask, call, path, pending } = await shop(app, page, "hi");
  await ask("files.write", { path: "sample-limit.txt", text: "Do not save" });
  await expect.poll(pending).toHaveLength(1);
  const [request] = await pending();
  // No expiry worker or renewal can rescue this short, server-side cutoff.
  setDeadline(app, request!.id, Date.now() + 6_000);
  await page.goto(app.url + path);
  const card = page.getByRole("article", { name: /sample-limit/ });
  const approve = card.getByRole("button", { name: "हाँ, करें", exact: true });
  await expect(approve).toBeEnabled();
  await expect(card).toContainText("इस अनुरोध का समय खत्म हो गया है", { timeout: 12_000 });
  await expect(approve).toHaveCount(0);
  expect(await pending()).toEqual([]);
  await expect(call("files.read", { path: "sample-limit.txt" })).rejects.toThrow();
});
