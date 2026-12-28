import { expect, test } from "./fixtures";

test("setup stays usable while discovery runs, fails and retries", async ({ page, fresh }) => {
  // Hold the scan independently of the engine's initial list. Never start a real program.
  let finish: ((response: object) => void) | undefined;
  let attempts = 0;
  const list = [
    {
      id: "codex",
      name: "Codex",
      kind: "program",
      state: "not_installed",
      fix: { kind: "install", label: "Install Codex" },
    },
    { id: "waiting", name: "Waiting", kind: "program", state: "not_installed", fix: null },
    { id: "openai", name: "OpenAI", kind: "api", state: "needs_sign_in", fix: { kind: "enter_key" } },
  ].map((p) => ({ ...p, connected: false, custom: false, models: [], limits: [] }));
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { id, op } = JSON.parse(String(message));
      if (op === "providers.list") return socket.send(JSON.stringify({ id, ok: list }));
      if (op !== "providers.detect") return host.send(message);
      attempts++;
      finish = (response) => socket.send(JSON.stringify({ id, ...response }));
    });
    host.onMessage((message) => socket.send(message));
  });
  await fresh.open(page);
  const check = page.getByRole("button", { name: "Check other AI options" });
  await expect(check).toBeEnabled();
  expect(attempts).toBe(0);
  await check.press("Enter");
  await expect.poll(() => attempts).toBe(1);
  const none = page.getByText("None was found on this computer.");
  const looking = page.getByText("Looking on this computer");
  const key = page.getByRole("button", { name: "Add key OpenAI" });
  await expect(looking).toBeVisible();
  await expect(none).toBeHidden();
  await expect(page.getByText("Waiting", { exact: true })).toBeHidden();
  await expect(page.getByRole("button", { name: "Look around first" })).toBeEnabled();
  await page.getByRole("button", { name: "Set up Codex" }).click();
  await expect(page.getByRole("dialog", { name: "Install Codex" })).toBeVisible();
  await page.keyboard.press("Escape");
  await key.click();
  await expect(page.getByLabel("Key", { exact: true })).toBeEditable();
  await page.keyboard.press("Escape");

  finish!({ error: { code: "unavailable", message: "Discovery was interrupted." } });
  await expect(none).toBeHidden();
  await expect(key).toBeEnabled();
  await page.getByRole("button", { name: "Try again", exact: true }).click();
  await expect.poll(() => attempts).toBe(2);
  await expect(looking).toBeVisible();
  list[1]!.fix = { kind: "install", label: "Install Waiting" };
  finish!({ ok: list });
  await expect(none).toBeVisible();
  await expect(page.getByRole("button", { name: "Set up Waiting" })).toBeEnabled();
});
