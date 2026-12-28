import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { ResourceDay } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { KEYS, expect, test } from "./fixtures";

test("owner opts in to local machine history, which survives restart and stays out of support export", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const workspace = await app.workspace("Synthetic Resource Workspace");
  const historyPath = join(app.home, "resource-days.json");
  const resourceCalls: unknown[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      try {
        const frame = JSON.parse(String(payload)) as { op?: string; input?: unknown };
        if (frame.op === "system.resources") resourceCalls.push(frame.input);
      } catch {
        // Ignore non-JSON frames.
      }
    }),
  );

  await app.open(page, "/settings/privacy", workspace);
  const section = page.getByRole("region", { name: "Diagnostics", exact: true });
  const toggle = section.getByRole("button", { name: "Daily machine usage", exact: true });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(section.getByRole("table", { name: "Daily machine usage" })).toHaveCount(0);
  expect(resourceCalls).toHaveLength(0);
  expect(existsSync(historyPath)).toBe(false);

  await toggle.click();
  const table = section.getByRole("table", { name: "Daily machine usage" });
  await expect(table.locator("tbody tr")).toHaveCount(7);
  await expect(table.locator("tbody tr").first()).toContainText("1 check");
  expect(resourceCalls).toEqual([{ include_daily: true }]);
  const days = JSON.parse(readFileSync(historyPath, "utf8")) as ResourceDay[];
  expect(days).toHaveLength(7);
  expect(days[0]!.checks).toBe(1);
  for (const day of days) {
    expect(Object.keys(day).sort()).toEqual([
      "checks",
      "cpu_percent",
      "day",
      "disk_percent",
      "memory_percent",
    ]);
    for (const value of [day.cpu_percent, day.memory_percent, day.disk_percent]) {
      if (value != null) expect(Number.isInteger(value) && value >= 0 && value <= 100).toBe(true);
    }
  }
  const readings = [days[0]!.cpu_percent, days[0]!.memory_percent, days[0]!.disk_percent];
  expect(readings.some((value) => value != null)).toBe(true);
  const formatted = readings.map((value) =>
    value == null ? "Unavailable" : new Intl.NumberFormat("en", { style: "percent" }).format(value / 100),
  );
  await expect(table.locator("tbody tr").first().locator("td")).toHaveText(formatted);
  await expect(table.locator("tbody tr").nth(1)).toContainText("No samples");

  await section.getByRole("button", { name: "Review diagnostics", exact: true }).click();
  const downloadPromise = page.waitForEvent("download");
  await section.getByRole("button", { name: "Export diagnostics", exact: true }).click();
  const download = await downloadPromise;
  const exported = JSON.parse(readFileSync((await download.path())!, "utf8"));
  expect(Object.keys(exported).sort()).toEqual(["database_ok", "failed_jobs", "format", "version"]);
  expect(JSON.stringify(exported)).not.toContain("Synthetic Resource Workspace");
  expect(JSON.stringify(exported)).not.toContain("resource-days");

  const historyBeforeViewer = readFileSync(historyPath, "utf8");
  const viewerCall = await viewer(app, page, [workspace], "Synthetic Observer");
  await page.goto(app.url + "/settings/privacy");
  await expect(page.getByText("Saved chat drafts", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Daily machine usage", exact: true })).toHaveCount(0);
  await expect(viewerCall("system.resources", { include_daily: true }, workspace)).rejects.toThrow();
  expect(readFileSync(historyPath, "utf8")).toBe(historyBeforeViewer);

  await app.kill();
  await app.restart();
  expect(readFileSync(historyPath, "utf8")).toBe(historyBeforeViewer);
  await app.open(page, "/settings/privacy", workspace);
  const reopened = page.getByRole("region", { name: "Diagnostics", exact: true });
  await reopened.getByRole("button", { name: "Daily machine usage", exact: true }).click();
  const restored = reopened.getByRole("table", { name: "Daily machine usage" });
  await expect(restored.locator("tbody tr")).toHaveCount(7);
  const after = JSON.parse(readFileSync(historyPath, "utf8")) as ResourceDay[];
  const originalDay = after.find((row) => row.day === days[0]!.day);
  expect(originalDay?.checks).toBeGreaterThanOrEqual(days[0]!.checks);
  if (after[0]!.day === days[0]!.day) {
    expect(after[0]!.checks).toBeGreaterThan(days[0]!.checks);
    await expect(restored.locator("tbody tr").first()).toContainText(`${after[0]!.checks} checks`);
  }
});
