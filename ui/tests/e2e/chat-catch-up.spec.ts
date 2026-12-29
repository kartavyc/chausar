import type { Page } from "@playwright/test";
import type { Conversation, GroupCatchUp, Message, Pairing } from "../../src/contracts";
import { caller } from "./seed";
import { test, expect, type Stage } from "./fixtures";

async function member(app: Stage, ws: string, name: string) {
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name, code }),
  });
  const { ok } = (await result.json()) as { ok: { token: string } };
  return { token: ok.token, call: caller(app.url, ok.token) };
}
async function room(app: Stage, n = 60) {
  const ws = await app.workspace("Story workshop");
  const { id, agent_ids } = (await app.call(
    "conversations.create",
    { kind: "group", title: "Venue team" },
    ws,
  )) as Conversation;
  const other = (await app.call("conversations.create", { title: "Notes" }, ws)) as Conversation;
  const mina = await member(app, ws, "Mina");
  const hari = await member(app, ws, "Hari");
  const [audience] = (await app.call("people.audiences", { for_post: true }, ws)) as {
    review: { revision: string };
  }[];
  async function write(which: typeof mina, text: string) {
    return (await which.call(
      "messages.post_to_team",
      {
        conversation_id: id,
        request_id: crypto.randomUUID(),
        text,
        expected_agents: agent_ids.toSorted(),
        expected_access: audience!.review.revision,
      },
      ws,
    )) as Message;
  }
  const messages: Message[] = [];
  for (let i = 1; i <= n; i++) {
    messages.push(
      await write(i % 2 === 1 ? mina : hari, "Plan " + i + " · " + "Room details. ".repeat(1 + (i % 5))),
    );
  }
  const status = async () => (await app.call("conversations.catch_up", { id }, ws)) as GroupCatchUp;
  const read = async () => ((await app.call("conversations.get", { id }, ws)) as Conversation).unread;
  return { ws, id, other, mina, hari, write, messages, status, read };
}
const plan = (p: Page, i: number) => p.getByRole("log").getByText(new RegExp("^Plan " + i + " ·"));
const scrub = (p: Page) => p.getByRole("slider", { name: "Jump through new messages" });
const button = (p: Page, name: string) => p.getByRole("button", { name, exact: true });

test("open at the first unseen post and keep separate desktop scroll positions through an agent reply", async ({
  app,
  page,
  context,
}, info) => {
  const { ws, id, messages, status, read, mina, hari } = await room(app);
  await app.call("conversations.read", { id, message_id: messages[4]!.id }, ws);
  // Two desktop panes share the same login and browser locks. The native
  // window bridge is a stand-in, as in agent-window.spec.ts.
  await context.addInitScript(
    ({ url, token, ws }) => {
      sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, ws);
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: { core: { invoke: async () => {} }, event: { listen: async () => () => {} } },
      });
    },
    { url: app.url, token: app.token, ws },
  );
  const second = await context.newPage();
  await page.goto(app.url + "/chat/" + id);
  await expect(plan(page, 6)).toBeInViewport();
  await expect(scrub(page)).toHaveValue("1");
  await expect(scrub(page)).toHaveAttribute("aria-valuetext", /Hari.*Team post/);
  await scrub(page).focus();
  await scrub(page).press("ArrowRight");
  await expect(plan(page, 7)).toBeInViewport();
  await expect(scrub(page)).toHaveValue("2");
  await button(page, "Next new message").click();
  await expect(scrub(page)).toHaveValue("3");
  await button(page, "Previous new message").click();
  await expect(scrub(page)).toHaveValue("2");
  await page.locator("textarea[data-message]").fill("Waiting for the venue");
  await second.goto(app.url + "/chat/" + id);
  await expect(scrub(second)).toHaveValue("1");
  await scrub(second).fill("23");
  await expect(plan(second, 28)).toBeInViewport();
  await expect(scrub(second)).toHaveValue("23");
  expect(await read()).toBe(55);
  expect((await status()).points[0]?.id).toBe(messages[5]?.id);
  expect(app.ai.seen).toHaveLength(0);
  await page.screenshot({ path: info.outputPath("catch-up.png"), animations: "disabled" });
  app.ai.turns = [{ when: "Set up the room", steps: [() => ({ text: "Room ready." })] }];
  await hari.call("messages.send", { conversation_id: id, text: "Set up the room" }, ws);
  await expect.poll(read).toBe(57);
  await expect(plan(page, 7)).toBeInViewport();
  await expect(plan(second, 28)).toBeInViewport();
  await expect(page.locator("textarea[data-message]")).toHaveValue("Waiting for the venue");
  await button(second, "First new message").click();
  await expect(scrub(second)).toHaveValue("1");
  await button(second, "Latest").click();
  await expect(second.getByText("Room ready.", { exact: true }).last()).toBeInViewport();
  await expect.poll(read).toBe(0);
  await expect(second.getByRole("log").getByText("Asked an agent")).toBeInViewport();
  await expect(scrub(page)).toHaveValue("2");
  await expect(plan(page, 7)).toBeInViewport();
  expect(((await mina.call("conversations.catch_up", { id }, ws)) as GroupCatchUp).total).toBe(32);
  expect(((await hari.call("conversations.catch_up", { id }, ws)) as GroupCatchUp).total).toBe(31);
  await second.close();
});

test("Hindi slider fits a phone and an explicit result link wins over catch-up", async ({
  app,
  page,
}, info) => {
  const { ws, id, messages, read } = await room(app, 22);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ theme: "dark", language: "hi" })),
  );
  await app.open(page, "/chat/" + id, ws);
  const slider = page.getByRole("slider", { name: "नए संदेशों में आगे-पीछे जाएँ" });
  await expect(slider).toHaveValue("1");
  await slider.fill("9");
  await expect(plan(page, 9)).toBeInViewport();
  await expect(slider).toHaveValue("9");
  await expect(slider).toHaveAttribute("aria-valuetext", /Mina/);
  // Wait for the owner controls, which arrive after the slider's first render.
  await expect(page.getByRole("button", { name: "टीम की बातचीत की सेटिंग खोलें" })).toBeInViewport();
  await expect(page.getByRole("button", { name: "चर्चाएँ", exact: true })).toBeInViewport({ ratio: 1 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  expect(await read()).toBe(22);
  await page.screenshot({ path: info.outputPath("catch-up-hi.png"), animations: "disabled" });
  await page.reload();
  await expect(slider).toHaveValue("1");
  await page.goto(app.url + "/chat/" + id + "?message=" + messages[13]!.id);
  await expect(plan(page, 14)).toBeInViewport();
  await expect(slider).toHaveCount(0);
  expect(await read()).toBe(22);
  expect(app.ai.seen).toHaveLength(0);
});

test("scroll beyond 200, reach Latest and mark a teammate’s post unread while drafting elsewhere", async ({
  app,
  page,
}, info) => {
  const { ws, id, read, other } = await room(app, 212);
  await app.open(page, "/chat/" + id, ws);
  await expect(scrub(page)).toHaveAttribute("max", "200");
  await expect(plan(page, 1)).toBeInViewport();
  await expect(page.getByText("Scroll past 200 for more")).toBeVisible();
  await scrub(page).fill("200");
  await expect(plan(page, 200)).toBeInViewport();
  await expect(plan(page, 201)).toBeInViewport();
  await expect(scrub(page)).toHaveValue("200");
  await expect(page.getByText("200 of 212 new")).toBeVisible();
  expect(await read()).toBe(212);
  await page.screenshot({ path: info.outputPath("long-catch-up.png"), animations: "disabled" });
  await page.getByRole("log").evaluate((el) => {
    el.scrollTop += 320;
  });
  await expect(plan(page, 204)).toBeInViewport();
  await button(page, "Latest").click();
  await expect(plan(page, 212)).toBeInViewport();
  await expect.poll(read).toBe(0);
  await page.goto(app.url + "/chat/" + other.id);
  const draft = page.locator("textarea[data-message]").last();
  await draft.fill("My other note");
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const venue = page.getByRole("link", { name: /Venue team/ }).first();
  await venue.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark as unread" }).click();
  await expect.poll(read).toBe(1);
  await venue.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark as read" }).click();
  await expect.poll(read).toBe(0);
  await expect(draft).toHaveValue("My other note");
  expect(new URL(page.url()).pathname).toBe("/chat/" + other.id);
  expect(app.ai.seen).toHaveLength(0);
});

test("slow metadata never clears unread or overrides the reader’s own scroll", async ({ app, page }) => {
  const { ws, id, read } = await room(app, 40);
  let release: (() => void) | undefined;
  let received = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let held: string | number | undefined;
    server.onMessage((raw) => {
      if (held !== undefined && JSON.parse(raw.toString()).id === held) received = true;
      socket.send(raw);
    });
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "conversations.catch_up") {
        held = req.id;
        release = () => server.send(raw);
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/chat/" + id, ws);
  await expect.poll(() => !!release).toBe(true);
  await expect(plan(page, 40)).toBeInViewport();
  // The normal read-through timer fires after 150ms at the bottom.
  await page.waitForTimeout(350);
  expect(await read()).toBe(40);
  const log = page.getByRole("log");
  const behind = () => log.evaluate((e) => Math.round(e.scrollHeight - e.clientHeight - e.scrollTop));
  await log.hover();
  await page.mouse.wheel(0, -700);
  await expect.poll(behind).toBeGreaterThan(400);
  // Virtual rows can change the estimated total height while the same text
  // stays put. Compare the actual message under the reader's eyes.
  const saved = await log.evaluate(async (el) => {
    await document.fonts.ready;
    for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
    const bounds = el.getBoundingClientRect();
    const middle = (bounds.top + bounds.bottom) / 2;
    const row = Array.from(el.querySelectorAll<HTMLElement>("[data-index]")).find((item) => {
      const { top, bottom } = item.getBoundingClientRect();
      return top <= middle && bottom > middle;
    });
    if (!row) throw new Error("The middle of the conversation is blank");
    return { index: row.dataset.index, top: row.getBoundingClientRect().top };
  });
  release?.();
  await expect.poll(() => received).toBe(true);
  await page.waitForTimeout(350);
  await expect(scrub(page)).toHaveCount(0);
  const same = log.locator(`[data-index="${saved.index}"]`);
  await expect(same).toBeInViewport();
  const top = await same.evaluate((row) => row.getBoundingClientRect().top);
  expect(Math.abs(top - saved.top)).toBeLessThan(2);
  expect(await read()).toBe(40);
  expect(app.ai.seen).toHaveLength(0);
});

test("a short group opens without controls when everything fits", async ({ app, page }) => {
  const { ws, id, read } = await room(app, 2);
  await app.open(page, "/chat/" + id, ws);
  await expect(plan(page, 1)).toBeInViewport();
  await expect(plan(page, 2)).toBeInViewport();
  await expect.poll(read).toBe(0);
  await expect(scrub(page)).toHaveCount(0);
  expect(app.ai.seen).toHaveLength(0);
});

test("opening a link to an older page keeps newer messages unread while it loads", async ({ app, page }) => {
  const { ws, id, read, messages } = await room(app, 52);
  let pages = 0;
  let release: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (
        req.op === "messages.list" &&
        req.input?.conversation_id === id &&
        req.input.before &&
        ++pages === 1
      ) {
        release = () => server.send(raw);
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/chat/" + id + "?message=" + messages[3]!.id, ws);
  await expect.poll(() => !!release).toBe(true);
  await expect(plan(page, 52)).toBeInViewport();
  await page.waitForTimeout(350);
  expect(await read()).toBe(52);
  expect(pages).toBe(1);
  release?.();
  await expect(plan(page, 4)).toBeInViewport();
  await expect(scrub(page)).toHaveCount(0);
  expect(await read()).toBe(52);
  await button(page, "Latest").click();
  await expect.poll(read).toBe(0);
  expect(app.ai.seen).toHaveLength(0);
});
