import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Task } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const hi of [false, true]) {
  test(`opt in and restore quiet work in ${hi ? "Hindi" : "English"}`, async ({ app, page }) => {
    const ws = await app.workspace("Fictional design studio");
    const quiet = (await app.call(
      "tasks.create",
      { title: "Review sample colours", brief: "Use the fictional catalogue's sample colours." },
      ws,
    )) as Task;
    const due = (await app.call(
      "tasks.create",
      { title: "Review scheduled mock-up", due_at: Date.now() + 86_400_000 },
      ws,
    )) as Task;
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      db.exec("PRAGMA busy_timeout=4000");
      db.prepare("UPDATE tasks SET updated_at=? WHERE id IN (?,?)").run(
        Date.now() - 15 * 86_400_000,
        quiet.id,
        due.id,
      );
    } finally {
      db.close();
    }
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "light" })),
      );
    await app.open(page, "/work", ws);
    await expect(page.getByRole("button", { name: /Review sample colours/ })).toBeVisible();
    const settings = hi ? "काम अलग रखने की सेटिंग" : "Set-aside settings";
    await page.getByRole("button", { name: settings }).click();
    const dialog = page.getByRole("dialog", { name: settings });
    const check = dialog.getByRole("checkbox", {
      name: hi ? "लंबे समय से अछूते काम अपने आप अलग रखें" : "Set aside quiet tasks automatically",
    });
    await expect(check).not.toBeChecked();
    await check.click();
    await expect(check).toBeChecked();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("button", { name: /Review sample colours/ })).toHaveCount(0);
    await expect(page.getByRole("button", { name: /Review scheduled mock-up/ })).toBeVisible();

    const filter = page.getByRole("combobox", { name: hi ? "काम और चैट छाँटें" : "Work filter" });
    await filter.click();
    await page.getByRole("option", { name: hi ? "अलग रखे गए काम" : "Set-aside tasks" }).click();
    await expect(page.getByRole("button", { name: /Review scheduled mock-up/ })).toHaveCount(0);
    await page.getByRole("button", { name: /Review sample colours/ }).click();
    await expect(page.getByText("Use the fictional catalogue's sample colours.")).toBeVisible();
    const restore = page.getByRole("button", { name: hi ? "बोर्ड पर वापस लाएँ" : "Restore to board" });
    await restore.click();
    await expect(restore).toHaveCount(0);
    await expect(
      page.getByText(hi ? "अलग रखे गए कामों में कोई मेल नहीं मिला" : "No matching set-aside tasks"),
    ).toBeVisible();
    await filter.click();
    await page.getByRole("option", { name: hi ? "सभी काम" : "All tasks" }).click();
    await expect(page.getByRole("button", { name: /Review sample colours/ })).toBeVisible();
  });
}
