import { test, expect } from "./fixtures";

// Keep program detection, checks and downloads inside the fixture. The settings UI
// must make the two choices independently and never request a switch on reload.
test("hourly checks do not authorize a download or replace the chosen Codex copy", async ({
  page,
  fresh,
}, info) => {
  const providers = await fresh.call("providers.list");
  const chosen = { version: "0.182.0", sha256: "cd".repeat(32), bytes: 120000000 };
  const decisions: unknown[] = [];
  let hourly = false;
  let automatic = false;
  await page.setViewportSize({ width: 375, height: 745 });
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    host.onMessage((msg) => socket.send(msg));
    socket.onMessage((msg) => {
      const { op, id, input } = JSON.parse(String(msg));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "providers.detect") return reply(providers);
      if (op !== "providers.codex_program" && op !== "providers.codex_status") return host.send(msg);
      if (op === "providers.codex_program") {
        decisions.push(input);
        if (input.action === "check") {
          expect(typeof input.hourly).toBe("boolean");
          hourly = input.hourly;
          if (!hourly) automatic = false;
        } else {
          expect(input.action).toBe("automatic_downloads");
          expect(hourly).toBe(true);
          automatic = input.enabled;
        }
      }
      reply({
        revision: "mac",
        system_found: true,
        selected: chosen.sha256,
        copies: [chosen],
        release_check: {
          hourly,
          preference: "review-" + decisions.length,
          automatic_downloads: automatic,
          last_checked_at: null,
          next_check_at: hourly ? 1800500000000 : null,
          outcome: "never",
        },
      });
    });
  });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  // Even when initial program detection is stale, the host already has a selected copy.
  const copies = button("Manage Codex");
  await fresh.open(page, "/settings/ai");
  await copies.click();
  await expect(button("Turn on hourly checks")).toBeVisible();
  await expect(button("Turn on automatic downloads")).toHaveCount(0);
  expect(decisions).toEqual([]);
  await button("Turn on hourly checks").click();
  const enable = button("Turn on automatic downloads");
  await enable.click();
  const review = page.getByRole("dialog", { name: "Download new Codex releases automatically?" });
  await expect(review).toContainText("512 MiB");
  await page.keyboard.press("Escape");
  await expect(review).toHaveCount(0);
  expect(decisions).toEqual([{ action: "check", hourly: true, preference: "review-0" }]);
  await enable.click();
  await review.getByRole("button", { name: "Turn on automatic downloads" }).click();
  await expect(button("Turn off automatic downloads")).toBeVisible();
  expect(decisions[1]).toEqual({
    action: "automatic_downloads",
    enabled: true,
    preference: "review-1",
    revision: "mac",
  });
  await page.reload();
  await copies.click();
  await expect(button("Turn off automatic downloads")).toBeVisible();
  await expect(button("Use 0.182.0")).toHaveCount(0);
  expect(decisions).toHaveLength(2);
  await button("Turn off automatic downloads").evaluate((el) => el.scrollIntoView({ block: "center" }));
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
  ).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("download-consent.png") });
  await button("Turn off hourly checks").click();
  await expect(button("Turn on hourly checks")).toBeVisible();
  await expect(button("Turn off automatic downloads")).toHaveCount(0);
  await button("Turn on hourly checks").click();
  await expect(enable).toBeVisible();
  expect(decisions.slice(2)).toEqual([
    { action: "check", hourly: false, preference: "review-2" },
    { action: "check", hourly: true, preference: "review-3" },
  ]);
});
