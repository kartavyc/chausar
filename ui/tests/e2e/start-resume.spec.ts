import { desktopComputers } from "./computers";
import { KEYS, expect, test } from "./fixtures";

test("desktop resumes the list, exits nested setup one step at a time and returns to the requested file", async ({
  page,
  fresh,
}) => {
  const ws = await fresh.workspace("Jasmine Printing");
  const text = "Private quote for a batch of notebooks";
  const file = (await fresh.call("files.write", { path: "Quotes/batch.txt", text }, ws)) as { id: string };
  fresh.ai.asked = [];
  await desktopComputers(page, fresh, ws, []);
  const address = "http://tauri.localhost/files?path=Quotes&file=" + file.id;
  await page.setViewportSize({ width: 360, height: 720 });
  await page.goto(address);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("No AI plan").press("Enter");
  await expect(page.getByRole("heading", { name: "Without an AI plan" })).toBeFocused();
  await button("Try an example").press("Enter");
  await page.getByRole("dialog").getByRole("button", { name: "Choose an AI" }).click();
  await expect(page).toHaveURL(address);
  await expect(page.getByRole("heading", { name: "Without an AI plan" })).toBeVisible();
  await button("Other AI options").press("Enter");
  await button("Join a team or switch computers").press("Enter");
  await button("Join by invitation").press("Enter");
  const invite = page.getByRole("dialog", { name: "Join by invitation" });
  await expect(invite).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(button("Join by invitation")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("heading", { name: "Connect AI" })).toBeFocused();
  await expect(button("Show fewer options")).toBeVisible();
  await page.reload();
  await expect(button("Show fewer options")).toBeVisible();
  await button("Check other AI options").press("Escape");
  await expect(button("Other AI options")).toBeFocused();
  await page.reload();
  await expect(button("Other AI options")).toHaveAttribute("aria-expanded", "false");
  await button("Other AI options").press("Enter");
  await button("Add key OpenAI").press("Enter");
  const key = page.getByLabel("Key", { exact: true });
  await key.fill(KEYS.wrong);
  await key.press("Escape");
  await expect(button("Add key OpenAI")).toBeFocused();
  expect(fresh.ai.asked).toEqual([]);
  await button("Add key OpenAI").press("Enter");
  await expect(key).toHaveValue("");
  await key.fill(KEYS.good);
  await key.press("Enter");
  await expect(button("Versions")).toBeVisible();
  await expect(page).toHaveURL(address);
  expect(fresh.ai.asked).toHaveLength(1);
  expect(JSON.stringify(fresh.ai.asked)).not.toContain(text);
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
});

test("looking around exits a standalone setup page without a connection", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Saffron Studio");
  await desktopComputers(page, fresh, ws, []);
  fresh.ai.asked = [];
  await page.goto("http://tauri.localhost/start");
  await page.getByRole("button", { name: "Look around first" }).press("Enter");
  await expect(page).toHaveURL("http://tauri.localhost/");
  await expect(page.getByRole("textbox", { name: "Draft a request" })).toBeVisible();
  expect(fresh.ai.asked).toEqual([]);
});

test("an installed OpenCode offers a reviewed check before a key and reports test and save separately", async ({
  page,
  fresh,
}) => {
  const ws = await fresh.workspace("Kite Workshop");
  const model = "opencode/beam-free";
  const warning = "Review access to the fixture program.";
  const openai = {
    id: "openai",
    name: "OpenAI",
    kind: "api",
    state: "off",
    connected: false,
    custom: false,
    models: [],
    limits: [],
  };
  const installed = {
    ...openai,
    id: "opencode",
    name: "OpenCode",
    kind: "program",
    before_connect: warning,
    works_here: true,
  };
  const connected = {
    ...installed,
    connected: true,
    default: true,
    state: "unhealthy",
    models: [{ id: model, name: model }],
  };
  const answered = { ...connected, state: "ready", answered_at: 1, backup_revision: "tested" };
  let current: object = installed;
  const calls: string[] = [];
  const answer = Promise.withResolvers<void>();
  const save = Promise.withResolvers<void>();
  await desktopComputers(page, fresh, ws, []);
  // Pause each operation separately. No program is launched and no key is sent.
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    host.onMessage((message) => socket.send(message));
    socket.onMessage(async (message) => {
      const { op, id, input } = JSON.parse(String(message));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "providers.list") return reply([openai, current]);
      if (op === "providers.connect") {
        calls.push(op);
        expect(input).toMatchObject({ id: "opencode", agreed: true, reviewed_access: warning });
        current = connected;
        return reply(current);
      }
      if (op === "providers.test") {
        calls.push(op);
        expect(input).toEqual({ id: "opencode", model });
        await answer.promise;
        current = answered;
        return reply({ ok: true, provider: current });
      }
      if (op === "providers.set_default") {
        calls.push(op);
        expect(input).toEqual({ id: "opencode", model, reviewed: "tested" });
        await save.promise;
        return reply({ default: { provider_id: "opencode", model } });
      }
      host.send(message);
    });
  });
  await page.goto("http://tauri.localhost/");
  const check = page.getByRole("button", { name: "Check OpenCode models" });
  await expect(check).toBeVisible();
  await expect(page.getByRole("button", { name: "Add key OpenAI" })).toBeHidden();
  await check.press("Enter");
  await page.getByRole("button", { name: "Cancel", exact: true }).press("Enter");
  await expect(check).toBeFocused();
  expect(calls).toEqual([]);
  await check.press("Enter");
  await page.getByRole("button", { name: "Agree and connect" }).click();
  const dialog = page.getByRole("dialog", { name: "Choose a model from OpenCode" });
  await dialog.getByRole("radio", { name: model }).check();
  await expect(dialog).toContainText("availability and prices can change");
  expect(calls).toEqual(["providers.connect"]);
  await dialog.getByRole("button", { name: "Test and use by default" }).click();
  await expect(dialog.getByRole("status")).toContainText("Testing " + model);
  answer.resolve();
  await expect(dialog.getByRole("status")).toContainText("Saving " + model);
  save.resolve();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("heading", { name: "Connect AI" })).toBeVisible();
  expect(calls).toEqual(["providers.connect", "providers.test", "providers.set_default"]);
});

test("the selected plan stays with this Mac across reload, Back and a saved host visit", async ({
  page,
  fresh,
  second,
}, info) => {
  const ws = await fresh.workspace("Cedar Studio");
  await second.workspace("Paper Studio");
  const host = new URL(second.url).host;
  await desktopComputers(page, fresh, ws, [
    { id: host, name: "Studio", url: second.url, token: second.token },
  ]);
  await page.setViewportSize({ width: 390, height: 844 });
  const calls: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    server.onMessage((message) => socket.send(message));
    socket.onMessage((message) => {
      const { op, id } = JSON.parse(String(message));
      if (
        op?.startsWith("providers.") &&
        ![
          "providers.list",
          "providers.choices",
          "providers.codex_status",
          "providers.opencode_status",
        ].includes(op)
      ) {
        calls.push(op);
        if (op === "providers.find_local_servers") {
          const ok = [
            { name: "Ollama", base_url: "http://127.0.0.1:11434/v1", status: "available", models: [] },
            {
              name: "LM Studio",
              base_url: "http://127.0.0.1:1234/v1",
              status: "available",
              models: [{ id: "paper-model", name: "Paper" }],
            },
          ];
          return socket.send(JSON.stringify({ id, ok }));
        }
        return socket.send(
          JSON.stringify({ id, error: { code: "denied", message: "Unexpected provider action" } }),
        );
      }
      server.send(message);
    });
  });
  const main = page.getByRole("main");
  const button = (name: string) => main.getByRole("button", { name, exact: true });
  const heading = (name: string) => main.getByRole("heading", { name, exact: true });
  const switchHost = button("Join a team or switch computers");
  const chatGPT = "ChatGPT with Codex";
  const claude = "Claude with Claude Code";
  await page.goto("http://tauri.localhost/");
  await expect(heading("Do you have an AI plan?")).toBeVisible();
  await expect(button("Add key OpenAI")).toBeHidden();
  await page.screenshot({ path: info.outputPath("plans.png"), animations: "disabled" });
  await button(chatGPT).press("Enter");
  await expect(heading(chatGPT)).toBeFocused();
  await expect(main).toContainText("without your chats or files");
  await page.reload();
  await expect(heading(chatGPT)).toBeVisible();
  await expect(button(claude)).toBeHidden();
  await heading(chatGPT).press("Escape");
  await expect(heading("Do you have an AI plan?")).toBeFocused();
  await button(claude).click();
  await main.getByRole("radio", { name: "हिन्दी" }).click();
  await expect(heading("Claude Code वाला Claude प्लान")).toBeVisible();
  expect(await main.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await main.getByRole("radio", { name: "English" }).click();
  await switchHost.click();
  await expect(main).toContainText("Chausar won’t rent a server for you.");
  await button("Open " + host).click();
  await expect(main).toContainText("Your work and AI sign-ins are saved on this server.");
  await expect(heading("Do you have an AI plan?")).toBeVisible();
  await button("No AI plan").click();
  await expect(heading("Without an AI plan")).toBeVisible();
  await expect(button("Check this computer")).toBeHidden();
  await switchHost.click();
  await button("This computer").click();
  await expect(heading(claude)).toBeVisible();
  await button("Back").click();
  await button("No AI plan").click();
  await expect(button("Check this computer")).toBeVisible();
  expect(calls).toEqual([]);
  await button("Check this computer").press("Enter");
  await expect(main.getByLabel("Model to test")).toBeFocused();
  await expect(main).toContainText("Download a model in Ollama");
  await main.getByLabel("Model to test").selectOption({ label: "Paper (paper-model)" });
  await expect(main).toContainText("Test paper-model at http://127.0.0.1:1234/v1");
  await expect(button("Test and connect")).toBeVisible();
  await page.reload();
  await expect(heading("Without an AI plan")).toBeVisible();
  await expect(button("Test and connect")).toBeHidden();
  expect(calls).toEqual(["providers.find_local_servers"]);
});

test("Mac setup shows an existing Codex transfer after reload without starting another one", async ({
  page,
  fresh,
}) => {
  const ws = await fresh.workspace("Rose Letterpress");
  await desktopComputers(page, fresh, ws, []);
  let active = false;
  const actions: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    server.onMessage((message) => socket.send(message));
    socket.onMessage((message) => {
      const { op, id } = JSON.parse(String(message));
      if (op === "providers.codex_status") {
        const download = active
          ? { id: "fixture-transfer", version: "1.0.0", received: 25_000_000, total: 100_000_000 }
          : null;
        return socket.send(
          JSON.stringify({ id, ok: { revision: "one", system_found: false, copies: [], download } }),
        );
      }
      if (op === "providers.codex_program") {
        actions.push(op);
        return socket.send(JSON.stringify({ id, error: { code: "denied", message: "Unexpected download" } }));
      }
      server.send(message);
    });
  });
  await page.goto("http://tauri.localhost/");
  await page.getByRole("button", { name: "ChatGPT with Codex" }).click();
  await expect(page.getByRole("button", { name: "Get Codex" })).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveCount(0);
  active = true;
  await page.reload();
  const row = page.getByRole("listitem").filter({ hasText: "Codex" });
  await expect(row.getByRole("progressbar", { name: "Downloading Codex" })).toHaveAttribute(
    "aria-valuenow",
    "25",
  );
  await expect(row).toContainText("25.0 of 100.0 MB");
  await expect(row.getByRole("button", { name: "Cancel download" })).toBeVisible();
  expect(actions).toEqual([]);
});

test("desktop checks a newly installed app on request without connecting it", async ({ page, fresh }) => {
  const ws = await fresh.workspace("River Prints");
  await desktopComputers(page, fresh, ws, []);
  await page.setViewportSize({ width: 320, height: 700 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const app = {
    id: "claude",
    name: "Claude Code",
    kind: "program",
    custom: false,
    connected: false,
    default: false,
    models: [],
    limits: [],
  };
  const calls: string[] = [];
  let installed = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    host.onMessage((message) => socket.send(message));
    socket.onMessage((message) => {
      const { id, op, input } = JSON.parse(String(message));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "providers.list")
        return reply([
          installed
            ? { ...app, state: "off" }
            : { ...app, state: "not_installed", fix: { kind: "install", label: "Set up Claude Code" } },
        ]);
      if (op === "providers.recheck") {
        expect(input).toEqual({ id: "claude" });
        calls.push(op);
        installed = true;
        return reply([{ id: "claude", status: "present" }]);
      }
      if (op?.startsWith("providers.") && op !== "providers.choices") {
        calls.push(op);
        return socket.send(
          JSON.stringify({ id, error: { code: "denied", message: "Unexpected provider action" } }),
        );
      }
      host.send(message);
    });
  });
  await page.goto("http://tauri.localhost/");
  const main = page.getByRole("main");
  const button = (name: string) => main.getByRole("button", { name, exact: true });
  const plan = button("Claude with Claude Code");
  await expect(plan).toHaveAccessibleDescription("Install Claude Code first");
  await expect(button("No AI plan")).toHaveAccessibleDescription(
    "Look for AI on this computer without signing in.",
  );
  await main.getByRole("radio", { name: "हिन्दी" }).click();
  await expect(button("Claude Code वाला Claude प्लान")).toHaveAccessibleDescription(
    "पहले Claude Code इंस्टॉल करें",
  );
  expect(await main.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await main.getByRole("radio", { name: "English" }).click();
  await plan.press("Enter");
  const steps = main.getByRole("list", { name: "Setup steps for Claude Code" });
  await expect(steps.locator('[aria-current="step"]')).toContainText("Install");
  expect(calls).toEqual([]);
  await button("Check for Claude Code again").press("Enter");
  const result = main.getByText("Claude Code was found. Connect it to continue.");
  await expect(result).toBeFocused();
  await expect(steps.locator('[aria-current="step"]')).toContainText("Connect");
  await page.keyboard.press("Tab");
  await expect(button("Use it Claude Code")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(plan).toHaveAccessibleDescription("App found. Check your connection next.");
  await expect(main.getByRole("heading", { name: "Do you have an AI plan?" })).toBeFocused();
  expect(calls).toEqual(["providers.recheck"]);
});

test("a shop owner installs OpenCode, resumes the chosen model and retries only the save", async ({
  page,
  fresh,
}, info) => {
  const ws = await fresh.workspace("Tulip Signs");
  await desktopComputers(page, fresh, ws, []);
  await page.setViewportSize({ width: 320, height: 720 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const address = "http://tauri.localhost/files?path=Signs";
  const model = "opencode/beam-free";
  const review = "Review the fixture program before opening it.";
  const absent = {
    id: "opencode",
    name: "OpenCode",
    kind: "program",
    state: "not_installed",
    connected: false,
    default: false,
    custom: false,
    models: [],
    limits: [],
    fix: { kind: "install", label: "Install OpenCode", url: "https://example.invalid/fixture" },
    before_connect: review,
    works_here: false,
  };
  const plan = { ...absent, id: "claude", name: "Claude Code", state: "off", fix: null };
  const installed = { ...absent, state: "off", fix: null };
  const listed = {
    ...installed,
    connected: true,
    default: true,
    state: "unhealthy",
    work_revision: "listed",
    models: [
      { id: "another/paid", name: "Paid account", is_default: true },
      { id: model, name: "Beam" },
    ],
  };
  const calls: string[] = [];
  let current: object = absent;
  let saved = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    host.onMessage((message) => socket.send(message));
    socket.onMessage((message) => {
      const { id, op, input } = JSON.parse(String(message));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      const fail = (message: string) =>
        socket.send(JSON.stringify({ id, error: { code: "unavailable", message } }));
      if (!op?.startsWith("providers.")) return host.send(message);
      if (op === "providers.opencode_status") return reply(null);
      if (op === "providers.list") return reply([plan, current]);
      if (op === "providers.choices")
        return reply(saved ? { default: { provider_id: "opencode", model } } : {});
      calls.push(op);
      if (op === "providers.recheck") {
        expect(input).toEqual({ id: "opencode" });
        const missing = calls.length === 1;
        if (!missing) current = installed;
        return reply([{ id: "opencode", status: missing ? "missing" : "present" }]);
      }
      if (op === "providers.connect") {
        expect(input).toMatchObject({ id: "opencode", agreed: true, reviewed_access: review });
        current = listed;
        return reply(current);
      }
      if (op === "providers.test") {
        expect(input).toEqual({ id: "opencode", model });
        current = { ...listed, state: "ready", answered_at: 1, work_revision: "answered" };
        return reply({ ok: true, provider: current });
      }
      if (op === "providers.allow_work") {
        expect(input).toEqual({ id: "opencode", allowed: true, reviewed: "answered" });
        current = { ...current, works_here: true, work_revision: "allowed", backup_revision: "reviewed" };
        return reply(current);
      }
      if (op === "providers.set_default") {
        expect(input).toEqual({ id: "opencode", model, reviewed: "reviewed" });
        if (calls.filter((name) => name === op).length === 1)
          return fail("The fixture could not save the model.");
        saved = true;
        return reply({ default: { provider_id: "opencode", model } });
      }
      return fail("Unexpected provider operation");
    });
  });
  const main = page.getByRole("main");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const stage = main.locator('[aria-current="step"]');
  await page.goto(address);
  await expect(button("No AI plan")).toHaveAccessibleDescription(
    "Set up OpenCode to look for models that don’t need a key.",
  );
  await button("No AI plan").press("Enter");
  await expect(stage).toContainText("Install");
  await expect(button("Check OpenCode models")).toBeHidden();
  await button("Set up OpenCode").press("Enter");
  await expect(page.getByRole("dialog")).toContainText("Open its instructions");
  await page.keyboard.press("Escape");
  expect(calls).toEqual([]);
  const check = button("Check for OpenCode again");
  await check.press("Enter");
  await expect(main).toContainText("Finish installing OpenCode");
  await page.reload();
  await expect(stage).toContainText("Install");
  await main.getByRole("radio", { name: "हिन्दी" }).click();
  await expect(stage).toContainText("इंस्टॉल करें");
  await expect(main).toContainText("निर्देश ‘सेट अप’ में देखें");
  await expect(main.locator(".anim-rise[aria-hidden=true]")).toHaveCSS("animation-name", "none");
  expect(await main.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("opencode-install-hi.png"), animations: "disabled" });
  await main.getByRole("radio", { name: "English" }).click();
  await check.press("Enter");
  await expect(main.getByText("OpenCode was found. Check its models next.")).toBeFocused();
  await expect(stage).toContainText("Models");
  await page.keyboard.press("Tab");
  await expect(button("Check OpenCode models")).toBeFocused();
  await page.keyboard.press("Enter");
  await button("Agree and connect").press("Enter");
  const dialog = page.getByRole("dialog", { name: "Choose a model from OpenCode" });
  const beam = dialog.getByRole("radio", { name: /Beam/ });
  await expect(button("Test it")).toBeDisabled();
  await beam.press("Space");
  await expect(beam).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(button("Choose a model OpenCode")).toBeFocused();
  await expect(stage).toContainText("Test");
  await page.reload();
  await expect(page.getByRole("heading", { name: "Without an AI plan" })).toBeVisible();
  await expect(dialog).toBeHidden();
  await button("Choose a model OpenCode").press("Enter");
  await expect(beam).toBeChecked();
  await expect(dialog.getByRole("radio", { name: /Paid account/ })).not.toBeChecked();
  await expect(dialog).toContainText("It may cost money");
  expect(calls).toEqual(["providers.recheck", "providers.recheck", "providers.connect"]);
  await button("Test it").press("Enter");
  await expect(button("Review access")).toBeEnabled();
  await button("Review access").press("Enter");
  await button("Allow for this business").press("Enter");
  await expect(button("Save as usual model")).toBeEnabled();
  await button("Save as usual model").press("Enter");
  await expect(dialog).toContainText("Save again here without sending another test.");
  await button("Save as usual model").press("Enter");
  await expect(dialog).toBeHidden();
  expect(saved).toBe(true);
  await expect(page).toHaveURL(address);
  expect(calls.slice(3)).toEqual([
    "providers.test",
    "providers.allow_work",
    "providers.set_default",
    "providers.set_default",
  ]);
});
