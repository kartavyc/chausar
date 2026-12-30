import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// Intercept the whole computer boundary, including passive reads. No request
// can reach the test runner's desktop, even if a new operation appears.
async function fakeMac(page: Page) {
  const mac = {
    platform: "macos",
    control: false,
    screen: false,
    links: true,
    viewer: false,
    hostOwner: true,
    locked: false,
    failCheck: false,
    failOpen: false,
    delay: false,
    release: undefined as (() => void) | undefined,
    opened: [] as unknown[],
    unexpected: [] as string[],
  };
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((raw) => {
      const { id, op, input } = JSON.parse(String(raw));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "people.me" && !mac.hostOwner) {
        return reply({ role: "owner", host_owner: false, device_id: "fictional-paired-owner" });
      }
      if (!String(op).startsWith("computer.")) return host.send(raw);
      const fail = () =>
        socket.send(JSON.stringify({ id, error: { code: "conflict", message: "Fixture failure" } }));
      if (op === "computer.sessions")
        return reply({
          active: [],
          handoff: { available: false, can_request: false },
          view_role: mac.viewer ? "viewer" : "host",
          view_starts: 0,
          team_view_available: false,
          live_view_available: false,
          starts: 0,
        });
      if (op === "computer.status") {
        if (mac.viewer) mac.unexpected.push(op);
        if (mac.failCheck) return fail();
        const guide = (permission: string) => ({
          permission,
          steps: "Fictional settings",
          settings_url: mac.links ? "fixture:" + permission : null,
        });
        const guidance = mac.locked
          ? [{ permission: "session", steps: "Desktop unavailable" }]
          : [
              ...(!mac.screen ? [guide("screen_recording")] : []),
              ...(!mac.control ? [guide("accessibility")] : []),
            ];
        const status = {
          state: "stopped",
          revision: 7,
          shared: false,
          last_active_at: 0,
          permissions: {
            platform: mac.platform,
            verified: false,
            control: mac.control,
            screen: mac.screen,
            guidance,
          },
          allowed_apps: {},
        };
        if (mac.delay) {
          mac.delay = false;
          mac.release = () => reply(status);
          return;
        }
        return reply(status);
      }
      if (op === "computer.open_settings") {
        mac.opened.push(input);
        return mac.failOpen ? fail() : reply({ permission: input.permission, steps: "Fictional settings" });
      }
      if (op === "computer.apps" || op === "computer.history") return reply([]);
      if (op === "computer.client_activity") return reply({ clients: [], checked_at: Date.now() });
      if (op === "computer.activity") return reply({ items: [], more: false });
      if (op === "computer.machine_list") return reply({ configured: false, machines: [], assignments: [] });
      mac.unexpected.push(op);
      fail();
    });
  });
  return mac;
}

const back = (page: Page) => page.evaluate(() => window.dispatchEvent(new Event("focus")));

for (const hi of [false, true]) {
  test(`Mac permission guide checks only the chosen settings and leaves work stopped (${hi ? "hi" : "en"})`, async ({
    page,
    app,
  }, info) => {
    const mac = await fakeMac(page);
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    await page.setViewportSize(hi ? { width: 390, height: 760 } : { width: 1050, height: 720 });
    await app.open(page, "/settings/computer", await app.workspace(hi ? "नमूना दुकान" : "Juniper Studio"));
    const title = hi ? "Mac की अनुमतियाँ" : "Mac permissions";
    const row = page.getByRole("region", { name: title });
    const start = row.getByRole("button", { name: hi ? "Mac की अनुमतियाँ समझें" : "Mac permission guide" });
    const dialog = page.getByRole("dialog", { name: title });
    const control = dialog.getByRole("button", { name: hi ? /^ऐप चलाना/ : /^Control apps/ });
    const screen = dialog.getByRole("button", { name: hi ? /^स्क्रीन देखना/ : /^See the screen/ });
    const settings = dialog.getByRole("button", {
      name: hi ? "System Settings खोलें" : "Open System Settings",
    });
    const retry = dialog.getByRole("button", { name: hi ? "फिर जाँचें" : "Check again", exact: true });
    const allowed = hi ? "अनुमति है" : "Allowed";
    const missing = hi ? "अभी अनुमति नहीं" : "Not allowed yet";
    await expect(row).toHaveCount(1);
    await expect(row.getByText(missing, { exact: true })).toHaveCount(2);
    await start.scrollIntoViewIfNeeded();
    if (!hi) await page.screenshot({ path: info.outputPath("mac-permissions-settings.png") });
    await start.focus();
    await page.keyboard.press("Enter");
    await expect(control).toBeFocused();
    await expect(dialog).toContainText("System & App Protection Override");
    await page.keyboard.press("Tab");
    await expect(screen).toBeFocused();
    await page.keyboard.press("Space");
    await expect(screen).toHaveAttribute("aria-pressed", "true");
    await expect(dialog).toContainText("Screen & System Audio Recording");
    await expect(screen).toContainText(hi ? "क्लिक या टाइप नहीं" : "can’t click or type");
    await expect(settings).toBeVisible();
    expect(
      await dialog.evaluate((d) =>
        [d, ...d.querySelectorAll("div,button")].every((el) => el.scrollWidth <= el.clientWidth + 1),
      ),
    ).toBe(true);
    await page.screenshot({
      path: info.outputPath(hi ? "mac-permissions-hi-390.png" : "mac-permissions-en.png"),
    });
    expect(mac.opened).toEqual([]);
    await settings.click();
    await expect.poll(() => mac.opened).toEqual([{ permission: "screen_recording" }]);
    await expect(screen).toContainText(missing);
    mac.screen = true;
    await back(page);
    await expect(screen).toContainText(allowed);
    await expect(control).toContainText(missing);
    await expect(retry).toBeFocused();
    await expect(settings).toHaveCount(0);
    await control.click();
    await settings.click();
    await expect
      .poll(() => mac.opened)
      .toEqual([{ permission: "screen_recording" }, { permission: "accessibility" }]);
    mac.control = true;
    await retry.click();
    await expect(dialog).toContainText(hi ? "दोनों अनुमतियाँ चालू हैं" : "Both Mac permissions are on");
    await expect(settings).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("mac-permissions-checked.png") });
    await page.keyboard.press("Escape");
    await expect(start).toBeFocused();
    await expect(row.getByText(allowed, { exact: true })).toHaveCount(2);
    await expect(
      page.getByRole("button", { name: hi ? "फिर से अनुमति दें" : "Allow again", exact: true }),
    ).toBeVisible();
    expect(mac.unexpected).toEqual([]);
  });
}

test("Mac permission rechecks discard stale results and recover from failed checks and links", async ({
  app,
  page,
}, info) => {
  const mac = await fakeMac(page);
  mac.control = true;
  mac.failOpen = true;
  await page.setViewportSize({ width: 840, height: 530 });
  await app.open(page, "/settings/computer", await app.workspace("Acorn Books"));
  await page.getByRole("button", { name: "Mac permission guide" }).click();
  const dialog = page.getByRole("dialog", { name: "Mac permissions" });
  const retry = dialog.getByRole("button", { name: "Check again" });
  const settings = dialog.getByRole("button", { name: "Open System Settings" });
  await expect(dialog.getByRole("button", { name: /^See the screen/ })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await settings.click();
  await expect(dialog.getByRole("alert")).toContainText("Follow the steps above");
  await expect(dialog).toContainText("If the change hasn’t taken effect");
  await dialog.getByRole("alert").scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("settings-link-failed.png") });
  mac.failOpen = false;
  await settings.click();
  await expect.poll(() => mac.opened.length).toBe(2);
  mac.screen = true;
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(dialog).toContainText("Both Mac permissions are on");
  mac.delay = true;
  await retry.click();
  await expect.poll(() => !!mac.release).toBe(true);
  await expect(dialog).not.toContainText("Both Mac permissions are on");
  await expect(retry).toBeDisabled();
  mac.control = false;
  await back(page);
  const control = dialog.getByRole("button", { name: /^Control apps/ });
  await expect(control).toContainText("Not allowed yet");
  mac.release?.();
  await control.click();
  await expect(settings).toBeVisible();
  mac.failCheck = true;
  await retry.click();
  await expect(dialog).toContainText("Chausar couldn’t check permissions.");
  await expect(dialog.getByText("Unknown", { exact: true })).toHaveCount(2);
  await expect(settings).toHaveCount(0);
  mac.failCheck = false;
  mac.links = false;
  await retry.click();
  await expect(dialog).toContainText("Choose Accessibility");
  await expect(settings).toHaveCount(0);
  mac.locked = true;
  await back(page);
  await expect(dialog).toContainText("Desktop unavailable");
  await expect(dialog.getByText("Unavailable", { exact: true })).toHaveCount(2);
  await expect(settings).toHaveCount(0);
  mac.locked = false;
  mac.links = true;
  mac.control = true;
  await retry.click();
  await expect(dialog).toContainText("Both Mac permissions are on");
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("button", { name: "Mac permission guide" })).toBeFocused();
  expect(mac.opened).toEqual([{ permission: "screen_recording" }, { permission: "screen_recording" }]);
  expect(mac.unexpected).toEqual([]);
});

test("a paired viewer and a non-Mac host have no Mac settings actions", async ({ app, page }) => {
  const mac = await fakeMac(page);
  mac.viewer = true;
  await app.open(page, "/settings/computer", await app.workspace("Lilac Print"));
  await expect(page.getByText(/Open Chausar on the computer you want to control/)).toBeVisible();
  const guide = page.getByRole("button", { name: "Mac permission guide" });
  await expect(guide).toHaveCount(0);
  expect(mac.unexpected).toEqual([]);
  mac.viewer = false;
  // Even if the cached sessions response says host, a paired owner cannot use native links.
  mac.hostOwner = false;
  await page.reload();
  await guide.click();
  const dialog = page.getByRole("dialog", { name: "Mac permissions" });
  await expect(dialog).toContainText("on the Mac running your workspace");
  await expect(dialog.getByRole("button", { name: "Open System Settings" })).toHaveCount(0);
  mac.hostOwner = true;
  mac.platform = "linux";
  mac.locked = true;
  await page.reload();
  await expect(page.getByText("Desktop unavailable")).toBeVisible();
  await expect(guide).toHaveCount(0);
  await expect(page.getByRole("button", { name: /Open (System )?Settings/i })).toHaveCount(0);
  expect(mac.opened).toEqual([]);
  expect(mac.unexpected).toEqual([]);
});
