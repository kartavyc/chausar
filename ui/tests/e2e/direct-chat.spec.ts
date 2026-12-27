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
