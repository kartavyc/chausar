import type { Page } from "@playwright/test";
import type { Conversation, DirectPeople, Workspace } from "../../src/contracts";
import { expect, test, KEYS } from "./fixtures";
import { caller } from "./seed";

test("members message one another outside AI history, reply and switch people and tabs", async ({
  fresh,
  page,
  browser,
}, info) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const own = await fresh.workspace("Do not share");
  await fresh.open(page, "/settings/devices", own);
  await page.getByRole("button", { name: "Set up two people" }).click();
  const setup = page.getByRole("dialog", { name: "Set up two people" });
  await setup.getByRole("textbox", { name: "First person" }).fill("Mina");
  await setup.getByRole("textbox", { name: "Second person" }).fill("Hari");
  await setup.getByLabel("Shared workspace").fill("Workshop");
  await setup.getByRole("button", { name: "Create spaces and codes" }).click();
  const codes = setup.locator("code");
  await expect(codes).toHaveCount(2);
  const members = await Promise.all(
    (await codes.allTextContents()).map(async (code) => {
      const res = await fetch(fresh.url + "/api/pair", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ code }),
      });
      const { token } = (await res.json()).ok;
      const call = caller(fresh.url, token);
      const work = (await call("workspaces.list")) as Workspace[];
      const ws = work.find((w) => w.kind === "business")!.id;
      const personal = work.find((w) => w.kind === "personal")!.id;
      const team = ((await call("conversations.list", {}, ws)) as Conversation[])[0]!;
      const profile = await browser.newContext();
      const tab = await profile.newPage();
      await tab.goto(fresh.url + "/#token=" + token);
      await tab.goto(fresh.url + "/chat/" + team.id);
      const dir = async () => (await call("direct.people", {}, ws)) as DirectPeople;
      return { tab, call, ws, personal, dir };
    }),
  );
  const [a, b] = [members[0]!, members[1]!];
  const open = async (tab: Page, name: string) => {
    await tab.getByRole("button", { name: "Conversations", exact: true }).click();
    await tab.getByRole("button", { name: "Direct messages" }).click();
    await tab.getByRole("button", { name: new RegExp(name) }).click();
  };
  const from = a.tab,
    to = b.tab;
  const box = from.getByRole("textbox", { name: "Message Hari" });
  const hist = (tab: Page) => tab.getByRole("log", { name: "Direct message history" });
  try {
    await open(from, "Hari");
    await from.bringToFront();
    await box.fill("Please review the Riverside proposal tomorrow.");
    await expect.poll(async () => (await b.dir()).peers.find((p) => p.name === "Mina")?.typing).toBe(true);
    await from.getByRole("button", { name: "Server owner" }).click();
    await expect(from.getByRole("textbox", { name: "Message Server owner" })).toHaveValue("");
    await from.getByRole("button", { name: "Hari" }).click();
    await expect(box).toHaveValue("Please review the Riverside proposal tomorrow.");
    await box.press("Enter");
    await expect(hist(from).getByText(/Riverside proposal/)).toHaveCount(1);
    const unread = async () => (await b.dir()).peers.find((p) => p.name === "Mina")?.unread;
    await expect.poll(unread).toBe(1);
    const otherTab = await to.context().newPage();
    await otherTab.goto(fresh.url + "/chat/people");
    await expect(otherTab.getByRole("button", { name: /Mina/ })).toContainText("1");
    await otherTab.close();
    expect(await unread()).toBe(1);
    await to.bringToFront();
    await open(to, "Mina");
    await expect(hist(to).getByText(/Riverside proposal/)).toBeVisible();
    await expect.poll(unread).toBe(0);
    await hist(to).getByRole("button", { name: "Reply to this message" }).click();
    await to.getByRole("textbox", { name: "Message Mina" }).fill("I can review it at ten.");
    await to.getByRole("button", { name: "Send", exact: true }).click();
    await expect(hist(to).getByText("I can review it at ten.")).toBeVisible();
    await to.screenshot({ path: info.outputPath("people.png"), animations: "disabled" });
    await from.bringToFront();
    await expect(hist(from).getByText("I can review it at ten.")).toBeVisible();
    await expect(hist(from).locator("blockquote")).toContainText("Riverside proposal");
    await expect(hist(from).locator("blockquote")).toContainText("You");
    expect(await from.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
      "Riverside proposal",
    );
    await from.setViewportSize({ width: 390, height: 844 });
    await expect(box).toBeVisible();
    await from.screenshot({ path: info.outputPath("people-mobile.png"), animations: "disabled" });
    await from.getByRole("button", { name: "Back to people" }).click();
    await expect(box).toHaveCount(0);
    await from.getByRole("button", { name: /Hari/ }).click();
    await expect(hist(from).getByText("I can review it at ten.")).toBeVisible();
    const owner = (await fresh.call("direct.people", {}, a.ws)) as DirectPeople;
    expect(owner.peers.every((p) => p.latest === 0)).toBe(true);
    for (const person of [a, b]) {
      expect(await person.call("messages.search", { query: "Riverside" }, person.ws)).toEqual([]);
      expect(await person.call("conversations.list", {}, person.ws)).toHaveLength(1);
      await expect(person.call("direct.people", {}, person.personal)).rejects.toThrow();
    }
    await expect(a.call("direct.people", {}, b.personal)).rejects.toThrow();
  } finally {
    await from.context().close();
    await to.context().close();
  }
});

test("lost delivery confirmation can be retried only once and removal hides the thread", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Office");
  const pairing = (await fresh.call(
    "devices.pair_start",
    { role: "member", name: "Asha", workspaces: [ws] },
    ws,
  )) as { code: string };
  const res = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: pairing.code }),
  });
  const { token, device_id } = (await res.json()).ok;
  const member = caller(fresh.url, token);
  let sent = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let hide: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "direct.send" && ++sent === 1) hide = frame.id;
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (hide !== undefined && frame.id === hide && frame.ok) {
        socket.send(JSON.stringify({ id: hide, error: { code: "uncertain", message: "Test lost receipt" } }));
        hide = undefined;
      } else socket.send(message);
    });
  });
  await fresh.open(page, "/chat/people", ws);
  await page.getByRole("button", { name: /Asha/ }).click();
  const box = page.getByRole("textbox", { name: "Message Asha" });
  const send = page.getByRole("button", { name: "Send", exact: true });
  await box.fill("Check the venue for the demo.");
  await send.click();
  await expect(page.getByText("Test lost receipt")).toBeVisible();
  await expect(box).toHaveValue("Check the venue for the demo.");
  await send.click();
  await expect(box).toHaveValue("");
  expect(sent).toBe(2);
  await expect(page.getByRole("log").getByText("Check the venue for the demo.")).toHaveCount(1);
  const dir = (await member("direct.people", {}, ws)) as DirectPeople;
  expect(dir.peers.find((p) => p.owner)?.latest).toBe(1);
  await fresh.call("devices.revoke", { id: device_id });
  await expect(page.getByText("Check the venue for the demo.")).toHaveCount(0);
  await expect(box).toHaveCount(0);
});

for (const total of [20, 51]) {
  test(`direct messages open at the first of ${total} unread replies and keep the reader's place`, async ({
    fresh,
    page,
  }, info) => {
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await fresh.workspace("Lime Studio");
    const { code } = (await fresh.call(
      "devices.pair_start",
      { role: "member", name: "Ira", workspaces: [ws] },
      ws,
    )) as { code: string };
    const res = await fetch(fresh.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
    const member = caller(fresh.url, (await res.json()).ok.token);
    const directory = async () => (await fresh.call("direct.people", {}, ws)) as DirectPeople;
    const { me, peers } = await directory();
    const pair = { me, peer: peers[0]!.key };
    const unread = async () => (await directory()).peers[0]!.unread;
    const send = (text: string) =>
      member("direct.send", { pair: { me: pair.peer, peer: me }, text, client_id: crypto.randomUUID() }, ws);
    const seen = total > 50 ? 1 : 35;
    for (let i = 1; i <= seen; i++) await send("Previous update " + i);
    await fresh.call("direct.read", { pair, through: seen }, ws);
    for (let i = 1; i <= total; i++) {
      await send("Order update number " + i);
      if (i % 15 === 0)
        await fresh.call(
          "direct.send",
          { pair, text: "Recording the details", client_id: crypto.randomUUID() },
          ws,
        );
    }
    const hindi = total > 50;
    if (hindi) {
      await page.setViewportSize({ width: 375, height: 740 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", scheme: "dark" })),
      );
    }
    let pause = false;
    let release: (() => void) | undefined;
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        if (pause && JSON.parse(String(raw)).op === "direct.page") {
          pause = false;
          release = () => server.send(raw);
        } else server.send(raw);
      });
    });
    await fresh.open(page, "/chat/people", ws);
    await page.getByRole("button", { name: /Ira/ }).press("Enter");
    const log = page.getByRole("region", { name: hindi ? "संदेश पढ़ें" : "Browse messages" });
    const marker = log.getByRole("separator", { name: hindi ? "नए संदेश" : "New messages" });
    const start = log.getByText("Order update number 1", { exact: true });
    const last = log.getByText("Order update number " + total, { exact: true });
    await expect(last).toBeAttached();
    if (hindi) {
      const earlier = log.getByRole("button", { name: /ऊपर 4 अनपढ़े/ });
      await expect(earlier).toBeInViewport();
      await expect(start).toHaveCount(0);
      await expect(marker).toHaveCount(0);
      expect(await unread()).toBe(total);
      await page.screenshot({ path: info.outputPath("earlier.png"), animations: "disabled" });
      // Jumping to the last page cannot acknowledge unloaded replies. The
      // missing messages remain reachable without scrolling all the way up.
      await log.press("End");
      await expect(last).toBeInViewport();
      await expect(earlier).not.toBeInViewport();
      const recover = page.getByRole("button", { name: /ऊपर 4 अनपढ़े/ }).last();
      await expect(recover).toBeInViewport();
      expect(await unread()).toBe(total);
      await recover.press("Enter");
    }
    await expect(marker).toBeInViewport();
    await expect(start).toBeInViewport();
    await expect(last).not.toBeInViewport();
    expect(await marker.evaluate((el) => el.nextElementSibling?.textContent)).toContain(
      "Order update number 1",
    );
    expect(await unread()).toBe(total);
    await page.screenshot({
      path: info.outputPath(hindi ? "phone.png" : "desktop.png"),
      animations: "disabled",
    });
    await log.focus();
    await log.press("PageDown");
    await expect(start).not.toBeInViewport();
    await expect(last).not.toBeInViewport();
    await send("Last minute change");
    await expect(log.getByText("Last minute change")).toBeAttached();
    await expect(log.getByText("Last minute change")).not.toBeInViewport();
    await expect(start).not.toBeInViewport();
    expect(await unread()).toBe(total + 1);

    // Reproduce a covered window in a headless browser. Even when the user
    // had already reached the end, background arrivals must remain unread.
    await log.press("End");
    await expect.poll(unread).toBe(0);
    await expect(marker).toHaveCount(0);
    // A hidden page doesn't poll. Hide it with a request already in flight.
    pause = true;
    await send("Please confirm Monday");
    await expect.poll(() => Boolean(release)).toBe(true);
    await page.evaluate(() => {
      Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
      document.dispatchEvent(new Event("visibilitychange"));
    });
    release!();
    await expect(log.getByText("Please confirm Monday")).toBeInViewport();
    await expect(marker).toBeInViewport();
    expect(await unread()).toBe(1);
    await page.evaluate(() => {
      Reflect.deleteProperty(document, "visibilityState");
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await expect.poll(unread).toBe(0);
    if (!hindi) {
      // Normal pagination honours the reader's place when it prepends rows.
      await log.press("Home");
      const older = log.getByRole("button", { name: "Older direct messages" });
      await expect(older).toBeInViewport();
      const anchor = log.getByText("Previous update 9", { exact: true });
      await expect(anchor).toBeInViewport();
      const y = await anchor.evaluate((el) => el.getBoundingClientRect().top);
      await older.press("Enter");
      await expect(log.getByText("Previous update 1", { exact: true })).toBeAttached();
      await expect
        .poll(async () => Math.abs((await anchor.evaluate((el) => el.getBoundingClientRect().top)) - y))
        .toBeLessThan(2);
    }
  });
}
