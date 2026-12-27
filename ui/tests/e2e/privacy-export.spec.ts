/** What Chausar knows about one person, as a file, beside forgetting them. */
import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./fixtures";

for (const s of [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const)
  test(`everything about a customer is saved as a file that says what it holds (${s.language} ${s.width})`, async ({
    page,
    app,
  }) => {
    const hi = s.language === "hi";
    const w = (en: string, hindi: string) => (hi ? hindi : en);
    const ws = await app.workspace(`Export Sweets ${s.language}`);
    const c = (await app.call(
      "objects.create",
      { type: "customer", fields: { name: "Imran Siddiqui", email: "imran@example.com" } },
      ws,
    )) as { id: string };
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    await app.open(page, `/customers?panel=customer:${c.id}`, ws);
    // Match the full label. The Hindi shortcut to the customer record also contains “और”.
    await expect(page.getByRole("heading", { name: "Imran Siddiqui" }).last()).toBeVisible();
    await page
      .getByRole("button", { name: w("More", "और"), exact: true })
      .last()
      .click();
    await page
      .getByRole("menuitem", { name: w("Everything held about this person", "इस व्यक्ति के बारे में रखा सब कुछ") })
      .click();
    const win = page.getByRole("dialog", { name: /Imran Siddiqui/ });
    await expect(win).toContainText(
      w("Their record, with every change made to it", "उनका रिकॉर्ड, उसमें हुए हर बदलाव के साथ"),
    );
    await expect(win).toContainText(w("Not in this file", "इस फ़ाइल में नहीं"));
    if (process.env.OUT)
      await page.screenshot({ path: `${process.env.OUT}/privacy-export-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
      )
      .toEqual([]);
    // Two files leave: a page to read, and the same as data.
    const saved = page.waitForEvent("download", (d) => d.suggestedFilename().endsWith(".json"));
    await win.getByRole("button", { name: w("Save the file", "फ़ाइल सेव करें") }).click();
    const file = await saved;
    expect(file.suggestedFilename()).toBe("Imran Siddiqui.json");
    const body = JSON.parse(readFileSync((await file.path()) ?? "", "utf8"));
    expect(body.records[0].record.id).toBe(c.id);
    expect(body.records[0].history.length).toBeGreaterThan(0);
  });
