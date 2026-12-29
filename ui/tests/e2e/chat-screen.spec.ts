import { test, expect } from "./fixtures";

test("only the covered screen selection is uploaded at Send", async ({ page, app }) => {
  const ws = await app.workspace("Screen question");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    let first = true;
    // No native invocation or real pixels. The first Mac selection is cancelled.
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string) => {
            if (name !== "select_screen") throw new Error(name);
            if (first) {
              first = false;
              return new ArrayBuffer(0);
            }
            const c = document.createElement("canvas");
            c.width = 640;
            c.height = 320;
            const ctx = c.getContext("2d")!;
            ctx.fillStyle = "#00ff00";
            ctx.fillRect(0, 0, 640, 320);
            ctx.fillStyle = "#ff0000";
            ctx.fillRect(300, 150, 40, 20);
            const blob = await new Promise<Blob>((resolve) => c.toBlob((b) => resolve(b!)));
            return blob.arrayBuffer();
          },
        },
      },
    });
  });
  let uploads = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await app.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  const ask = page.getByRole("button", { name: "Ask about screen" });
  await box.fill("Check this.");
  await ask.click();
  await expect(ask).toBeEnabled();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await ask.click();
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  // The sheet asynchronously returns focus to the button that opened it.
  // Wait for that handoff before typing a composer-only shortcut.
  await expect(ask).toBeFocused();
  await expect(box).toHaveValue("Check this.");
  await box.focus();
  await expect(box).toBeFocused();
  await box.press("Meta+Shift+s");
  const canvas = page.locator('canvas[aria-label="Screen selection"]');
  await expect(canvas).toBeVisible();
  const bounds = (await canvas.boundingBox())!;
  const mask = async () => {
    await page.mouse.move(bounds.x + bounds.width * 0.65, bounds.y + bounds.height * 0.65);
    await page.mouse.down();
    await page.mouse.move(bounds.x + bounds.width * 0.35, bounds.y + bounds.height * 0.35);
    await page.mouse.up();
  };
  await mask();
  await page.getByRole("button", { name: "Undo cover" }).click();
  await mask();
  await page.getByRole("textbox", { name: "Add a question" }).fill("What is visible?");
  await page.getByRole("button", { name: "Add to message" }).click();
  await expect(box).toHaveValue("Check this.\n\nWhat is visible?");
  await expect(page.getByRole("button", { name: "Remove Screen selection.png" })).toBeVisible();
  expect(uploads).toBe(0);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByRole("article").first()).toContainText("What is visible?");
  expect(uploads).toBe(1);
  // Read the image returned by the actual file service after send.
  const pixels = await page.getByRole("img", { name: "Screen selection.png" }).evaluate(async (element) => {
    const bitmap = element as HTMLImageElement;
    await bitmap.decode();
    const ctx = new OffscreenCanvas(640, 320).getContext("2d")!;
    ctx.drawImage(bitmap, 0, 0);
    return [
      [320, 160],
      [5, 5],
    ].map(([x, y]) => Array.from(ctx.getImageData(x!, y!, 1, 1).data));
  });
  expect(pixels).toEqual([
    [0, 0, 0, 255],
    [0, 255, 0, 255],
  ]);
});

test("a global selection stays private to a fresh draft, and discard never starts another capture", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Private screen question");
  await app.open(page, "/chat/new", ws);
  const original = page.getByRole("textbox", { name: /Message/ }).last();
  await original.fill("Leave this draft alone.");
  const preview = await page.context().newPage();
  let uploads = 0;
  preview.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await preview.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    if (location.pathname === "/chat/new" && !sessionStorage.getItem("test-selection")) {
      window.__CHAUSAR_SCREEN__ = true;
      sessionStorage.setItem("test-selection", "1");
    }
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args?: { action?: string }) => {
            // Theme discovery and the local update snapshot are separate from capture.
            // Keep every other command, including checks or downloads, in the strict log.
            if (name === "device_palettes") return { palettes: [], skipped: 0, limited: false };
            if (name === "desktop_update" && args?.action === "status" && Object.keys(args).length === 1)
              return {
                enabled: false,
                current: "1.0.0",
                available: null,
                prepared: null,
                restart_later: false,
              };
            const calls = JSON.parse(sessionStorage.getItem("calls") ?? "[]");
            sessionStorage.setItem("calls", JSON.stringify([...calls, name]));
            if (name !== "take_screen_selection") throw new Error(name);
            const canvas = document.createElement("canvas");
            canvas.width = 240;
            canvas.height = 120;
            const ctx = canvas.getContext("2d")!;
            ctx.fillStyle = "#003322";
            ctx.fillRect(0, 0, 240, 120);
            const blob = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!)));
            return [...new Uint8Array(await blob.arrayBuffer())];
          },
        },
      },
    });
  });
  await preview.goto(app.url + "/chat/new");
  const dialog = preview.getByRole("dialog", { name: "Ask about screen" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("Workspace: Private screen question");
  await dialog.getByRole("textbox").fill("Private question");
  await dialog.getByRole("button", { name: "Add to message" }).click();
  const scratch = preview.getByRole("textbox", { name: /Message/ }).last();
  await expect(scratch).toHaveValue("Private question");
  await expect(original).toHaveValue("Leave this draft alone.");
  expect(await preview.evaluate(() => localStorage.getItem("chausar.drafts"))).not.toContain(
    "Private question",
  );
  await preview.getByRole("button", { name: "Remove Screen selection.png" }).click();
  await preview.reload();
  await expect(scratch).toHaveValue("Leave this draft alone.");
  await expect(dialog).toHaveCount(0);
  expect(await preview.evaluate(() => JSON.parse(sessionStorage.getItem("calls") ?? "[]"))).toEqual([
    "take_screen_selection",
  ]);
  expect(uploads).toBe(0);
  await preview.close();
});

test("the system shortcut starts off and a conflict leaves it off", async ({ page, app }) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    let conflict = true;
    let enabled = false;
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args?: { enabled: boolean }) => {
            if (name !== "screen_shortcut") throw new Error(name);
            if (args?.enabled && conflict) {
              conflict = false;
              return Promise.reject("conflict");
            }
            if (args) enabled = args.enabled;
            return { enabled, combo: "alt+space" };
          },
        },
      },
    });
  });
  await app.open(page, "/settings/shortcuts", await app.workspace("Screen keys"));
  const toggle = page.getByRole("switch", { name: /Ask about screen from any app/ });
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await toggle.click();
  await expect(page.getByText(/This shortcut is unavailable/)).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect(page.getByText(/This shortcut is unavailable/)).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
});

test("the global screen keys can change while off and roll back when a replacement is taken", async ({
  page,
  app,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    type Shortcut = { combo: string; enabled: boolean };
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args?: Partial<Shortcut>) => {
            if (name !== "screen_shortcut") throw new Error(name);
            // Simulate an existing installation with the previous Mac shortcut.
            const old = JSON.parse(
              localStorage.getItem("test-screen-settings") ?? '{"combo":"mod+alt+shift+s","enabled":false}',
            ) as Shortcut;
            if (!args) return old;
            const log = JSON.parse(sessionStorage.getItem("test-screen-calls") ?? "[]");
            sessionStorage.setItem("test-screen-calls", JSON.stringify([...log, args]));
            const next = { ...old, ...args };
            if (next.enabled && next.combo === "mod+alt+shift+g") throw "conflict";
            localStorage.setItem("test-screen-settings", JSON.stringify(next));
            return next;
          },
        },
      },
    });
  });
  await app.open(page, "/settings/shortcuts", await app.workspace("Change system screen keys"));
  const toggle = page.getByRole("switch", { name: "Ask about screen from any app" });
  const record = page.getByRole("button", { name: "Change the shortcut for Ask about screen from any app" });
  const local = page.getByRole("button", { name: "Change the shortcut for Ask about screen", exact: true });
  const calls = () => page.evaluate(() => JSON.parse(sessionStorage.getItem("test-screen-calls") ?? "[]"));
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await record.click();
  await page.keyboard.press("Meta+Shift+Space");
  await expect(page.getByRole("alert")).toHaveText("Already used by “Agent dock”.");
  await page.keyboard.press("Meta+Shift+s");
  await expect(page.getByRole("alert")).toHaveText("Already used by “Ask about screen”.");
  await page.keyboard.press("Escape");
  await expect(record).toHaveAttribute("aria-pressed", "false");
  expect(await calls()).toEqual([]);

  await record.click();
  await page.keyboard.press("Meta+Alt+Shift+j");
  await expect(record.locator("kbd")).toHaveText("⌘⌥⇧J");
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  expect(await calls()).toEqual([{ combo: "mod+alt+shift+j" }]);

  await page.reload();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await expect(record.locator("kbd")).toHaveText("⌘⌥⇧J");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");

  await local.click();
  await page.keyboard.press("Meta+Alt+Shift+j");
  await expect(page.getByRole("alert")).toHaveText("Already used by “Ask about screen from any app”.");
  await page.keyboard.press("Escape");
  await expect(local.locator("kbd")).toHaveText("⌘⇧S");

  await record.click();
  await page.keyboard.press("Meta+Alt+Shift+g");
  await expect(page.getByRole("alert")).toContainText("This shortcut is unavailable.");
  await expect(record).toHaveAttribute("aria-pressed", "false");
  await expect(record.locator("kbd")).toHaveText("⌘⌥⇧J");
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await page.reload();
  await expect(record.locator("kbd")).toHaveText("⌘⌥⇧J");
  await expect(toggle).toHaveAttribute("aria-checked", "true");

  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await page.getByRole("button", { name: "Reset all shortcuts" }).click();
  await expect(record.locator("kbd")).toHaveText("⌥Space");
  await page.reload();
  await expect(record.locator("kbd")).toHaveText("⌥Space");
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  expect(await calls()).toEqual([
    { combo: "mod+alt+shift+j" },
    { enabled: true },
    { combo: "mod+alt+shift+g" },
    { enabled: false },
    { combo: "alt+space" },
  ]);
});

test("screen selection follows the focused composer shortcut and never enables global capture", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shortcut studio");
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args?: { enabled?: boolean }) => {
            if (name === "screen_shortcut") {
              if (args?.enabled) sessionStorage.setItem("global", "enabled");
              return { enabled: false, combo: "mod+alt+shift+s" };
            }
            if (name === "select_screen") {
              sessionStorage.setItem("picked", String(1 + Number(sessionStorage.getItem("picked"))));
              return new ArrayBuffer(0);
            }
            throw new Error(name);
          },
        },
      },
    });
  });
  await app.open(page, "/settings/shortcuts", ws);
  const screen = page.getByRole("button", { name: "Change the shortcut for Ask about screen", exact: true });
  await screen.click();
  await page.keyboard.press("Meta+Enter");
  await expect(page.getByText(/Already used by .Send/)).toBeVisible();
  await page.keyboard.press("Meta+Shift+j");
  await expect(screen).toHaveAttribute("aria-pressed", "false");
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("Keep this draft");
  const picked = () => page.evaluate(() => Number(sessionStorage.getItem("picked")));
  await box.press("Meta+Shift+s");
  expect(await picked()).toBe(0);
  await box.press("Meta+Shift+j");
  await expect.poll(picked).toBe(1);
  await expect(box).toHaveValue("Keep this draft");
  expect(await page.evaluate(() => sessionStorage.getItem("global"))).toBeNull();
});

test("an existing personal shortcut keeps priority when screen selection becomes available", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Personal shortcuts");
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    localStorage.setItem("chausar.prefs", JSON.stringify({ shortcuts: { keys: "mod+shift+s" } }));
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string) => {
            if (name === "select_screen") sessionStorage.setItem("screen", "requested");
            throw new Error(name);
          },
        },
      },
    });
  });
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("Stay with this conversation");
  await box.press("Meta+Shift+s");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  expect(await page.evaluate(() => sessionStorage.getItem("screen"))).toBeNull();
  await expect(box).toHaveValue("Stay with this conversation");
});
