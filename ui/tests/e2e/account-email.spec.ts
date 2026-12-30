import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import { expect, KEYS, test } from "./fixtures";

async function save(page: Page, host: string) {
  await page.getByLabel("Turnstile page address").fill(`https://${host}/verify`);
  await page.getByLabel("Turnstile secret key").fill(randomUUID());
  await page.getByLabel("Sender email address").fill("login@example.test");
  await page.getByLabel("Resend API key").fill(randomUUID());
  await page.getByRole("button", { name: "Save email settings" }).click();
}

const dialog = (page: Page) => page.getByRole("dialog", { name: "End email sessions on all devices?" });
const settings = (page: Page) => page.getByText("Email sign-in settings", { exact: true });
const turnOff = "Turn off email sign-in";
const conflict = "Email sign-in settings changed. Review them and try again.";

test("a delayed first setup and an old confirmation cannot replace settings from another window", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const workspace = await fresh.workspace("Email settings");
  // Delay only the first write, so both windows submit the same unconfigured revision.
  let release: (() => void) | undefined;
  let writes = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      if (JSON.parse(String(message)).op === "account.configure" && ++writes === 1) {
        release = () => host.send(message);
      } else host.send(message);
    });
    host.onMessage((message) => {
      // Miss the first notification. The conflict itself must refresh the form.
      if (release && JSON.parse(String(message)).event?.topic === "account") return;
      socket.send(message);
    });
  });
  await fresh.open(page, "/settings/account", workspace);
  const other = await page.context().newPage();
  await other.goto(fresh.url + "/settings/account");
  await save(page, "old.example.test");
  await expect.poll(() => !!release).toBe(true);
  await save(other, "new.example.test");
  await expect(other.getByRole("link", { name: /person check at new.example.test/ })).toBeVisible();
  release!();
  await expect(page.getByRole("alert").filter({ hasText: conflict })).toBeVisible();
  await expect(page.getByRole("link", { name: /person check at new.example.test/ })).toBeVisible();
  expect(writes).toBe(1);
  release = undefined;

  await settings(page).click();
  await save(page, "discard.example.test");
  await expect(dialog(page)).toContainText("This also cancels unused codes.");
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByLabel("Resend API key")).toHaveValue("");
  await expect(page.getByLabel("Turnstile secret key")).toHaveValue("");
  expect(writes).toBe(1);

  await page.getByRole("button", { name: turnOff }).click();
  await expect(dialog(page)).toBeVisible();
  expect(writes).toBe(1);
  await settings(other).click();
  await save(other, "latest.example.test");
  await dialog(other).getByRole("button", { name: "Save changes" }).click();
  await expect(other.getByRole("link", { name: /person check at latest.example.test/ })).toBeVisible();
  // This time let the notification through while the previous confirmation is open.
  await expect(page.locator('a[href="https://latest.example.test/verify"]')).toBeAttached();
  await dialog(page).getByRole("button", { name: turnOff }).click();
  await expect.poll(() => writes).toBe(2);
  await expect(page.getByRole("alert").filter({ hasText: conflict })).toBeVisible();
  await expect(page.getByRole("link", { name: /person check at latest.example.test/ })).toBeVisible();

  await settings(page).click();
  await expect(page.getByLabel("Turnstile page address")).toHaveValue("https://latest.example.test/verify");
  await page.getByRole("button", { name: turnOff }).click();
  await dialog(page).getByRole("button", { name: turnOff }).click();
  await expect(page.getByText("Email sign-in needs setup on the computer running Chausar.")).toBeVisible();
  await expect(page.getByRole("alert").filter({ hasText: conflict })).toHaveCount(0);
  expect(writes).toBe(3);
});

for (const hi of [false, true])
  test(
    "host profile, session review and revocation " + (hi ? "Hindi" : "English"),
    async ({ fresh, page }) => {
      await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
      const ws = await fresh.workspace("Kaveri");
      const invitation = (await fresh.call("devices.pair_start", {
        name: "Till",
        role: "viewer",
        workspaces: [ws],
      })) as { code: string };
      const pair = await fetch(fresh.url + "/api/pair", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ code: invitation.code, name: "Till", platform: "android" }),
      });
      const device = (await pair.json()).ok;
      expect(device.device_id).toBeTruthy();
      if (hi) {
        await page.setViewportSize({ width: 390, height: 844 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
        );
      }
      await fresh.open(page, "/settings/account", ws);
      await page
        .getByText(hi ? "मालिक की प्रोफ़ाइल और जुड़े डिवाइस" : "Owner profile and connected devices", {
          exact: true,
        })
        .click();
      await page.getByLabel(hi ? "मालिक का नाम" : "Owner display name").fill("मीरा");
      await page.getByRole("button", { name: hi ? "मालिक की प्रोफ़ाइल सहेजें" : "Save owner profile" }).click();
      await expect(page.getByText(hi ? "मालिक की प्रोफ़ाइल सहेज ली गई।" : "Owner profile saved.")).toBeVisible();
      expect(await fresh.call("account.profile", {})).toMatchObject({ display_name: "मीरा" });
      await page.getByRole("button", { name: hi ? "पहुँच बंद करें" : "End access", exact: true }).click();
      const prompt = page.getByRole("dialog");
      await expect(prompt).toContainText(device.device_id);
      await prompt.getByRole("button", { name: hi ? "अभी कनेक्शन बंद करें" : "Disconnect now" }).click();
      await expect(
        page.getByText(hi ? "किसी और डिवाइस को पहुँच नहीं दी गई है।" : "No other devices have access."),
      ).toBeVisible();
      const check = await fetch(fresh.url + "/api/op/workspaces.list", {
        method: "POST",
        headers: { "content-type": "application/json", authorization: "Bearer " + device.token },
        body: "{}",
      });
      expect(check.status).toBe(401);
    },
  );
