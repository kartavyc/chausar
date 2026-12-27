import { expect, test } from "./fixtures";

test("browser notices hide previews on first use and can pause or resume without giving access again", async ({
  app,
  page,
}, info) => {
  const workspace = await app.workspace("Private research");
  await page.addInitScript(() => {
    const alerts: { title: string; body: string }[] = [];
    Object.assign(window, {
      alerts,
      Notification: class {
        static permission: "granted" | "default" = "default";
        static async requestPermission() {
          this.permission = "granted";
          return this.permission;
        }
        constructor(title: string, options: NotificationOptions) {
          alerts.push({ title, body: options.body ?? "" });
        }
        close() {}
      },
    });
  });
  await app.open(page, "/settings/this-device", workspace);
  const enabled = page.getByRole("switch", { name: "Tell me when something needs me" });
  const previews = page.getByRole("switch", { name: "Show notice previews" });
  const send = page.getByRole("button", { name: "Send a test notice" });
  const latest = () => page.evaluate(() => (window as unknown as { alerts: unknown[] }).alerts.at(-1));
  await expect(enabled).not.toBeChecked();
  await enabled.click();
  await expect(previews).not.toBeChecked();
  await send.click();
  expect(await latest()).toEqual({ title: "Chausar", body: "Open Chausar to see the update." });
  await previews.click();
  await send.click();
  expect(await latest()).toEqual({ title: "This is a test", body: "A notice from Chausar looks like this." });
  await page.getByRole("button", { name: "15 minutes", exact: true }).click();
  await expect(send).toHaveCount(0);
  await expect(page.getByText(/Paused until/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("paused.png") });
  await page.getByRole("button", { name: "Resume notices" }).click();
  await expect(send).toBeVisible();
  await enabled.click();
  await enabled.click();
  await expect(previews).not.toBeChecked();
});

test("desktop settings control the shell even without browser notification support, and failed changes stay unconfirmed", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Native settings");
  await page.addInitScript(() => {
    Reflect.deleteProperty(window, "Notification");
    const prefs = { enabled: true, previews: false, muted_until: 0 };
    let refuse = true;
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (
            name: string,
            args: { test?: boolean; change?: { kind: string; on: boolean; minutes: number } } = {},
          ) => {
            if (name !== "notice_preferences") throw Error("unsupported");
            if (args.change) {
              const update = args.change;
              if (update.kind === "enabled") prefs.enabled = update.on;
              if (update.kind === "previews") {
                if (refuse) {
                  refuse = false;
                  throw Error("cannot save");
                }
                prefs.previews = update.on;
              }
              if (update.kind === "mute") prefs.muted_until = Date.now() + update.minutes * 60000;
            }
            if (args.test) sessionStorage.setItem("notice-test", "requested");
            return { ...prefs };
          },
        },
      },
    });
  });
  await app.open(page, "/settings/this-device", ws);
  const enabled = page.getByRole("switch", { name: "Tell me when something needs me" });
  const previews = page.getByRole("switch", { name: "Show notice previews" });
  await expect(enabled).toBeChecked();
  await previews.click();
  await expect(page.getByText(/could not confirm your notice settings/)).toBeVisible();
  await expect(previews).not.toBeChecked();
  await page.getByRole("button", { name: "Try again", exact: true }).click();
  await previews.click();
  await expect(previews).toBeChecked();
  await page.getByRole("button", { name: "1 hour", exact: true }).click();
  await page.getByRole("button", { name: "Resume notices" }).click();
  await page.getByRole("button", { name: "Send a test notice" }).click();
  await expect(page.getByText(/allow Chausar notifications in system settings/)).toBeVisible();
  expect(await page.evaluate(() => sessionStorage.getItem("notice-test"))).toBe("requested");
  await enabled.click();
  await expect(enabled).not.toBeChecked();
  await expect(previews).toHaveCount(0);
});
