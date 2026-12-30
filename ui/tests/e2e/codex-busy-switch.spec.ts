import { expect, test } from "./fixtures";

// The kernel checks the durable switch against two local programs in codex_program_queue.rs.
// Here a busy host stays busy long enough for a person to change their mind.
test("review the waiting copy before switching and withdraw it after reopening settings", async ({
  page,
  fresh,
}, info) => {
  const providers = await fresh.call("providers.list");
  const copy = { version: "0.182.0", sha256: "cb".repeat(32), bytes: 123400000 };
  const actions: unknown[] = [];
  let pending = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id, input } = JSON.parse(String(message));
      if (op === "providers.detect") return socket.send(JSON.stringify({ id, ok: providers }));
      if (op !== "providers.codex_status" && op !== "providers.codex_program") return host.send(message);
      if (op === "providers.codex_program") {
        actions.push(input);
        pending = input.action === "use";
      }
      const ok = {
        revision: pending ? "waiting" : "current",
        system_found: true,
        switch_busy: true,
        switch_review: pending ? "review-waiting" : "review-current",
        pending_switch: pending ? { id: "first", sha256: copy.sha256, needs_review: false } : null,
        available: copy,
        copies: [copy],
        selected: null,
        download: null,
      };
      socket.send(JSON.stringify({ id, ok }));
    });
    host.onMessage((message) => socket.send(message));
  });
  const open = async () => {
    await fresh.open(page, "/settings/ai");
    await page.getByRole("button", { name: /^(Get|Manage) Codex$/ }).click();
  };
  const use = page.getByRole("button", { name: "Use 0.182.0", exact: true });
  const keep = page.getByRole("button", { name: "Keep current copy", exact: true });
  await open();
  await use.click();
  const confirm = page.getByRole("dialog", { name: "Switch Codex for all workspaces?" });
  await expect(confirm).toContainText("Current work will finish first.");
  await page.keyboard.press("Escape");
  await expect(confirm).toBeHidden();
  expect(actions).toHaveLength(0);
  await use.click();
  await confirm.getByRole("button", { name: "Use 0.182.0" }).click();
  await expect(keep).toBeVisible();
  await expect(use).toBeDisabled();
  expect(actions).toEqual([
    { action: "use", sha256: copy.sha256, revision: "current", switch_review: "review-current" },
  ]);
  await page.goto("about:blank");
  await open();
  await expect(
    page.getByText("After current work finishes, waiting messages will use Codex 0.182.0."),
  ).toBeVisible();
  await keep.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("waiting.png"), animations: "disabled" });
  await keep.click();
  const cancel = page.getByRole("dialog", { name: "Keep the current Codex copy?" });
  await expect(cancel).toContainText("Waiting messages can continue with the current copy and account.");
  await cancel.getByRole("button", { name: "Keep current copy" }).click();
  await expect(keep).toHaveCount(0);
  await expect(use).toBeEnabled();
  expect(actions).toHaveLength(2);
  expect(actions[1]).toEqual({
    action: "cancel_switch",
    id: "first",
    revision: "waiting",
    switch_review: "review-waiting",
  });
});
