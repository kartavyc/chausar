import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";

// Entirely local stand-in for native replies. No endpoint or download in these tests.
async function desktop(page: Page, enabled: boolean) {
  await page.addInitScript((enabled) => {
    const actions: unknown[] = [];
    let checks = 0;
    let installs = 0;
    let downloaded: string | null = null;
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args: { action: string; version?: string }) => {
            if (name !== "desktop_update") throw Error("unsupported");
            const status = {
              current: "1.2.3",
              enabled,
              available: downloaded,
              prepared: downloaded ? 42 : null,
              restart_later: false,
            };
            if (args.action === "status") return status;
            actions.push(args);
            sessionStorage.setItem("updates", JSON.stringify(actions));
            if (args.action === "check") {
              checks++;
              if (checks === 1) throw new Error("private request details");
              if (checks === 2) return status;
              return { ...status, available: checks === 3 ? "1.2.4" : "1.2.5" };
            }
            if (args.action === "download") {
              if (args.version === "1.2.4") throw "changed";
              downloaded = args.version!;
              return { ...status, available: downloaded, prepared: 42 };
            }
            if (args.action === "discard") {
              downloaded = null;
              return { ...status, available: null, prepared: null };
            }
            if (args.action === "install") {
              if (!downloaded || (args as { prepared?: number }).prepared !== 42) throw "changed";
              installs++;
              if (installs === 1) throw "working";
              if (installs === 2) throw "signin";
              downloaded = null;
              if (installs === 3) throw "install";
              return { ...status, available: null, prepared: null };
            }
            throw Error("unexpected request");
          },
        },
      },
    });
  }, enabled);
  return () => page.evaluate(() => JSON.parse(sessionStorage.getItem("updates") ?? "[]"));
}

test("local desktop gives its version without contacting an update service", async ({ app, page }) => {
  const ws = await app.workspace("Manual update");
  const actions = await desktop(page, false);
  await app.open(page, "/settings/this-device", ws);
  await expect(page.getByText("Chausar 1.2.3", { exact: true })).toBeVisible();
  await expect(page.getByText("This build uses manual updates.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Check for updates" })).toHaveCount(0);
  expect(await actions()).toEqual([]);
});

test("an available update waits for review, and a changed version or failed install requires a fresh check", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Signed desktop");
  const actions = await desktop(page, true);
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/settings/this-device", ws);
  const check = page.getByRole("button", { name: "Check for updates" });
  const install = page.getByRole("button", { name: "Install update" });
  const restart = page.getByRole("button", { name: "Install and restart" });
  await expect(check).toBeVisible();
  expect(await actions()).toEqual([]);
  await check.click();
  await expect(page.getByText(/Could not check for updates/)).toBeVisible();
  await expect(page.getByText(/private request details/)).toHaveCount(0);
  await check.click();
  await expect(page.getByText("Chausar is up to date.")).toBeVisible();
  await check.click();
  await expect(page.getByText("Version 1.2.4 is available.")).toBeVisible();
  const download = page.getByRole("button", { name: "Download update" });
  await expect(install).toHaveCount(0);
  await download.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("device.png") });
  await download.click();
  await expect(page.getByText(/The update changed/)).toBeVisible();
  await check.click();
  await download.click();
  await expect(page.getByText("Version 1.2.5 is verified and ready.")).toBeVisible();
  await install.click();
  await expect(page.getByText("Install Chausar 1.2.5?")).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect((await actions()).filter((a: { action: string }) => a.action === "install")).toEqual([]);
  await install.click();
  await restart.click();
  const wait = page.getByRole("button", { name: "Restart when work finishes" });
  await expect(wait).toBeVisible();
  await page.screenshot({ path: info.outputPath("wait.png"), animations: "disabled" });
  await wait.click();
  await page.getByRole("button", { name: "Stop waiting" }).click();
  await install.click();
  await restart.click();
  await expect(page.getByText(/Finish or cancel sign-in/)).toBeVisible();
  await expect(wait).toHaveCount(0);
  await page.getByRole("button", { name: "Remove download" }).click();
  await expect(install).toHaveCount(0);
  await check.click();
  await download.click();
  await install.click();
  await restart.click();
  await expect(page.getByText(/could not verify or install/)).toBeVisible();
  await check.click();
  await download.click();
  await install.click();
  await restart.click();
  await expect(page.getByText("Restarting Chausar…")).toBeVisible();
  await expect(install).toHaveCount(0);
  const yes = { action: "install", version: "1.2.5", prepared: 42 };
  const checkAgain = [{ action: "check" }, { action: "download", version: "1.2.5" }];
  expect(await actions()).toEqual([
    ...Array(3).fill({ action: "check" }),
    { action: "download", version: "1.2.4" },
    ...checkAgain,
    yes,
    yes,
    { ...yes, action: "discard" },
    ...checkAgain,
    yes,
    ...checkAgain,
    yes,
  ]);
});

test("automatic restart waits for work to end and rechecks the same download", async ({ app, page }) => {
  const ws = await app.workspace("Wait for running work");
  await page.addInitScript(() => {
    let count = 0;
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args: { action: string; prepared?: number }) => {
            if (name !== "desktop_update") throw Error("unsupported");
            const status = { current: "1.0.0", enabled: true, available: "1.2.5", prepared: 51 };
            if (args.action === "status") return status;
            if (args.action !== "install" || args.prepared !== 51) throw "changed";
            if (++count === 1) throw "working";
            return { ...status, restart_later: true, prepared: null, available: null };
          },
        },
      },
    });
  });
  await app.open(page, "/settings/this-device", ws);
  await page.getByRole("button", { name: "Install update" }).click();
  await page.getByRole("button", { name: "Install and restart" }).click();
  await page.getByRole("button", { name: "Restart when work finishes" }).click();
  await expect(page.getByText(/Waiting for work to finish/)).toBeVisible();
  await expect(page.getByText(/Update installed. Quit and reopen/)).toBeVisible({ timeout: 15000 });
  await expect(page.getByRole("button", { name: "Install update" })).toHaveCount(0);
});

test("background downloads require separate consent and await explicit installation", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Background update");
  await page.addInitScript(() => {
    let status = {
      current: "1.0.0",
      enabled: true,
      available: null as string | null,
      prepared: null as number | null,
      restart_later: false,
      downloading: false,
      automatic_checks: { on: true, revision: 1, download: false },
    };
    const listeners = new Set<() => void>();
    Object.assign(window, {
      __TAURI__: {
        event: {
          listen: async (_name: string, callback: () => void) => {
            if (_name === "desktop-updates-changed") listeners.add(callback);
            return () => listeners.delete(callback);
          },
        },
        core: {
          invoke: async (
            _name: string,
            args: { action: string; consent?: { on: boolean; revision: number; download?: boolean } },
          ) => {
            if (_name !== "desktop_update") throw Error("unavailable");
            if (args.action === "status") return status;
            const actions = JSON.parse(sessionStorage.getItem("background-updates") ?? "[]");
            actions.push(args);
            sessionStorage.setItem("background-updates", JSON.stringify(actions));
            if (args.action === "automatic_checks" && args.consent) {
              if (args.consent.revision !== status.automatic_checks.revision) throw "preference_changed";
              status = {
                ...status,
                downloading: args.consent.download === true,
                automatic_checks: {
                  on: args.consent.on,
                  revision: args.consent.revision + 1,
                  download: args.consent.download ?? false,
                },
              };
              return status;
            }
            throw Error("unexpected request");
          },
        },
      },
      prepareSyntheticUpdate: () => {
        status = { ...status, downloading: false, available: "1.0.1", prepared: 7 };
        for (const notify of listeners) notify();
      },
    });
  });
  await app.open(page, "/settings/this-device", ws);
  const download = page.getByRole("switch", { name: "Download updates in the background" });
  await expect(download).not.toBeChecked();
  await download.click();
  await expect(page.getByText(/Downloading and verifying the update in the background/)).toBeVisible();
  await download.click();
  await expect(download).not.toBeChecked();
  await page.evaluate(() =>
    (window as unknown as { prepareSyntheticUpdate: () => void }).prepareSyntheticUpdate(),
  );
  await expect(page.getByText("Version 1.0.1 is verified and ready.")).toBeVisible();
  await page.getByRole("button", { name: "Install update" }).click();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("background-updates") ?? "[]"))).toEqual(
    [
      { action: "automatic_checks", consent: { on: true, revision: 1, download: true } },
      { action: "automatic_checks", consent: { on: true, revision: 2, download: false } },
    ],
  );
});

for (const hindi of [false, true]) {
  test(`the ${hindi ? "Hindi rail" : "sidebar"} opens a pending update for review without a new check`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Owner update");
    await page.addInitScript((hindi) => {
      if (hindi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", sidebar: "rail" }));
      let state = {
        current: "1.0.0",
        enabled: true,
        available: "1.0.1" as string | null,
        prepared: null as number | null,
        restart_later: false,
      };
      const listeners = new Set<() => void>();
      Object.assign(window, {
        __TAURI__: {
          event: {
            listen: async (event: string, listener: () => void) => {
              if (event === "desktop-updates-changed") listeners.add(listener);
              return () => listeners.delete(listener);
            },
          },
          core: {
            invoke: async (name: string, args: { action: string }) => {
              if (name !== "desktop_update") throw new Error("unsupported");
              if (args.action !== "status") sessionStorage.setItem("unexpected-action", args.action);
              return state;
            },
          },
        },
        changeOffer: (ready: boolean) => {
          state = { ...state, available: ready ? "1.0.1" : null, prepared: ready ? 7 : null };
          for (const notify of listeners) notify();
        },
      });
    }, hindi);
    await app.open(page, "/", ws);
    const review = page.getByRole("button", {
      name: hindi ? "ऐप का अपडेट देखें" : "Review app update",
      exact: true,
    });
    await expect(review).toBeVisible();
    const change = (ready: boolean) =>
      page.evaluate(
        (value) => (window as unknown as { changeOffer: (ready: boolean) => void }).changeOffer(value),
        ready,
      );
    await change(true);
    await expect(review).toHaveCount(0);
    const ready = page.getByRole("button", { name: hindi ? "अपडेट तैयार है" : "Update ready", exact: true });
    await ready.click();
    await expect(page.locator("#setting-app-updates")).toBeFocused();
    await expect(
      page.getByRole("button", { name: hindi ? "अपडेट इंस्टॉल करें" : "Install update" }),
    ).toBeVisible();
    await change(false);
    await expect(ready).toHaveCount(0);
    await expect(review).toHaveCount(0);
    expect(await page.evaluate(() => sessionStorage.getItem("unexpected-action"))).toBeNull();
  });
}

for (const hindi of [false, true]) {
  test(`a Nix install shows the running version offline in ${hindi ? "Hindi" : "English"} without acting on a cached download`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Managed installation");
    await page.addInitScript((hindi) => {
      if (hindi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", sidebar: "rail" }));
      Object.defineProperty(navigator, "onLine", { value: false });
      Object.assign(window, {
        __TAURI__: {
          core: {
            invoke: async (name: string, args: { action: string }) => {
              if (name !== "desktop_update") throw Error("unsupported");
              if (args.action !== "status") sessionStorage.setItem("unexpected-update", args.action);
              return {
                current: sessionStorage.getItem("installed") ?? "1.0.0",
                enabled: false,
                external: "nix",
                available: "1.0.1",
                prepared: 7,
                automatic_checks: { on: true, download: true, revision: 8 },
                restart_later: false,
              };
            },
          },
        },
      });
    }, hindi);
    await app.open(page, "/settings/this-device", ws);
    const panel = page.locator("#setting-app-updates");
    await expect(panel).toContainText("Chausar 1.0.0");
    await expect(panel).toContainText(hindi ? "Nix प्रोफ़ाइल" : "Nix profile");
    await expect(panel.getByRole("button")).toHaveCount(0);
    await expect(panel.getByRole("switch")).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: hindi ? "अपडेट तैयार है" : "Update ready", exact: true }),
    ).toHaveCount(0);
    await page.evaluate(() => sessionStorage.setItem("installed", "1.0.2"));
    await page.reload();
    await expect(panel).toContainText("Chausar 1.0.2");
    await expect(panel).not.toContainText("1.0.1");
    expect(await page.evaluate(() => sessionStorage.getItem("unexpected-update"))).toBeNull();
  });
}
