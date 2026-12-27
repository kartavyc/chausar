import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";
test("weekly calendar download includes future times but no private task instructions", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Weekly calendar");
  await app.call(
    "routines.save",
    {
      title: "Daily review",
      schedule: { cron: "0 9 * * *" },
      do: { op: "objects.query", input: { type: "customer", search: "Private phrase" } },
    },
    ws,
  );
  await app.open(page, "/routines?show=next", ws);
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download calendar" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("chausar-week.ics");
  const text = await readFile(await file.path(), "utf8");
  expect(text).toContain("SUMMARY:Daily review");
  expect(text).not.toContain("Private phrase");
  expect(text).not.toContain("objects.query");
  expect(text).toMatch(/DTSTART:\d{8}T\d{6}Z/);
});
