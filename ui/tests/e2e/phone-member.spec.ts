import { test, expect } from "./fixtures";
import type { ActiveSession, Pairing, Message, Conversation } from "../../src/contracts";

for (const hi of [true, false])
  test(
    "phone member reads real parts and sends once " + (hi ? "Hindi" : "English"),
    async ({ app, page }) => {
      const ws = await app.workspace("Kaveri Bazaar");
      await app.workspace("Hidden business");
      const chat = (await app.call("conversations.create", { title: "Tuesday stock" }, ws)) as Conversation;
      const { code } = (await app.call("devices.pair_start", {
        name: "Till phone",
        role: "member",
        workspaces: [ws],
      })) as Pairing;
      await page.setViewportSize({ width: 360, height: 780 });
      const errors: string[] = [];
      page.on("pageerror", (err) => errors.push(err.message));
      await page.goto(app.url + "/phone/" + (hi ? "#code=" + code : ""));
      expect(new URL(page.url()).hash).toBe("");
      const button = (name: string) => page.getByRole("button", { name, exact: true });
      if (hi) await button("हिन्दी").click();
      if (!hi) await page.locator("#pair-code").fill(code);
      await button(hi ? "पहुँच जाँचें" : "Review access").click();
      await expect(page.getByText("Kaveri Bazaar")).toBeVisible();
      await expect(page.getByText("Hidden business")).toHaveCount(0);
      expect(await app.call("account.sessions", {})).not.toContainEqual(
        expect.objectContaining({ platform: "mobile-member" }),
      );
      await button(hi ? "जुड़ें" : "Join").click();
      await button("Kaveri Bazaar").click();
      const phones = async () =>
        ((await app.call("account.sessions", {})) as ActiveSession[]).filter(
          (s) => s.platform === "mobile-member",
        );
      expect(await phones()).toMatchObject([{ role: "member" }]);
      await expect(page.getByText("Hidden business")).toHaveCount(0);
      await button("Tuesday stock").click();
      const message = "कितने बैग हैं? <em>review</em>";
      await page.getByRole("textbox").fill(message);
      await button(hi ? "भेजें" : "Send").click();
      await expect(page.getByText(message, { exact: false })).toBeVisible();
      await expect(page.locator("em")).toHaveCount(0);
      const saved = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
      expect(saved.filter((m) => m.parts.some((p) => p.type === "text" && p.text === message))).toHaveLength(
        1,
      );
      await button(hi ? "छिपाएँ" : "Hide").click();
      await expect(page.getByText(message, { exact: false })).toHaveCount(0);
      await button(hi ? "चैट दिखाएँ" : "Show chats").click();
      await button(hi ? "छिपाने पर लॉक करें" : "Lock when hidden").click();
      const phrase = crypto.randomUUID();
      const lock = page.getByLabel(hi ? "इस सत्र का पासफ़्रेज़" : "Session passphrase");
      await lock.fill(phrase);
      await button(hi ? "तय करके लॉक करें" : "Set and lock").click();
      const unlock = button(hi ? "लॉक खोलें" : "Unlock");
      await expect(unlock).toBeVisible();
      await lock.fill(crypto.randomUUID());
      await unlock.click();
      await expect(page.getByRole("alert")).toBeVisible();
      await expect(button("Kaveri Bazaar")).toHaveCount(0);
      await lock.fill(phrase);
      await unlock.click();
      await expect(button("Kaveri Bazaar")).toBeVisible();
      await button(hi ? "साइन आउट करें" : "Sign out").click();
      await expect(page.locator("#pair-code")).toBeVisible();
      await expect.poll(phones).toHaveLength(0);
      expect(errors).toEqual([]);
    },
  );

test("the installed web share handler keeps untrusted text local until the member chooses a draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Stationery");
  const chat = (await app.call("conversations.create", { title: "Supplies" }, ws)) as Conversation;
  const { code } = (await app.call("devices.pair_start", {
    name: "Paper",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const input = 'Pens <img src="x" onerror="alert(1)"> & $&';
  const sent: string[] = [];
  page.on("request", (req) => {
    if (req.url().includes("/api/") && req.postData()?.includes("Pens"))
      sent.push(new URL(req.url()).pathname);
  });
  await page.goto(app.url + "/phone/");
  await page.waitForFunction(() => Boolean(navigator.serviceWorker.controller));
  await page.goto("about:blank");
  await page.setContent(
    `<form action="${app.url}/phone/share" method="POST"><input name="text"><button>Share</button></form>`,
  );
  await page.getByRole("textbox").fill(input);
  await page.getByRole("button", { name: "Share" }).click();
  await expect(page.getByText("Shared text · not sent")).toBeVisible();
  expect(page.url()).toBe(app.url + "/phone/");
  await page.locator("#pair-code").fill(code);
  const click = (name: string) => page.getByRole("button", { name, exact: true }).click();
  await click("Review access");
  await click("Join");
  await click("Stationery");
  await click("Supplies");
  await page.getByRole("textbox").fill("Existing draft");
  await page.getByText("Review text").click();
  await expect(page.getByText(input, { exact: true })).toBeVisible();
  await expect(page.locator("aside img")).toHaveCount(0);
  await click("Add to this draft");
  await expect(page.getByRole("textbox")).toHaveValue("Existing draft\n" + input);
  expect(sent).toEqual([]);
  expect(await app.call("messages.list", { conversation_id: chat.id }, ws)).toEqual([]);
  await click("Hide");
  await expect(page.getByText(input)).toHaveCount(0);
});
