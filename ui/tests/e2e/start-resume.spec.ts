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
    works_here: false,
  };
  const connected = {
    ...installed,
    connected: true,
    default: true,
    state: "unhealthy",
    models: [{ id: model, name: model }],
  };
  const answered = { ...connected, state: "ready", answered_at: 1 };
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
        expect(input).toEqual({ id: "opencode", model });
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
