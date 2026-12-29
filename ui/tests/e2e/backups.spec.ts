/**
 * Bringing back a backup from Settings > Data: the list, what would be lost, bringing it back (the
 * engine stops and starts again by itself), what came back, and going back. English at 1440 in
 * light, Hindi at 390 in dark. A restore stopped part way is tested in crates/cli (backup.rs).
 */
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./fixtures";

const shots = process.env.OUT;

for (const s of [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const)
  test(`the owner brings back a backup and goes back from it (${s.language} ${s.width})`, async ({
    page,
    fresh,
  }) => {
    test.setTimeout(90_000);
    const hi = s.language === "hi";
    const w = (en: string, hindi: string) => (hi ? hindi : en);
    await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
    const ws = await fresh.workspace(`Meena Tiffins ${s.language}`);
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    await fresh.open(page, "/settings/data", ws);

    const backups = page.getByRole("region", { name: w("Backups", "बैकअप"), exact: true });
    await backups.getByRole("button", { name: w("Back up now", "अभी बैकअप लें") }).click();
    const row = backups.getByRole("listitem").first();
    await expect(row).toContainText(w("Checked", "जाँचा हुआ"));

    // Something said after the backup, which bringing it back will lose.
    await fresh.call("memory.save", { text: "Lunch boxes go out at eleven.", subject: "lunch.time" }, ws);
    const known = async () =>
      ((await fresh.call("memory.list", { state: "active" }, ws)) as { text: string }[]).map((m) => m.text);
    expect(await known()).toContain("Lunch boxes go out at eleven.");

    // Opened by keyboard: what would be lost, then bring it back.
    await row.getByRole("button").first().focus();
    await page.keyboard.press("Enter");
    const win = page.getByRole("dialog");
    await expect(win).toContainText(w("What would be lost", "क्या खो जाएगा"));
    await expect(win).toContainText(w("One thing an agent noted", "एक बात जो एजेंट ने नोट की"));
    if (shots) await page.screenshot({ path: `${shots}/backups-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
      )
      .toEqual([]);
    await win.getByRole("button", { name: w("Bring this back", "इसे वापस लाएँ") }).click();
    await page
      .getByRole("dialog")
      .last()
      .getByRole("button", { name: w("Bring this back", "इसे वापस लाएँ") })
      .click();

    // Chausar stops, puts it back and starts again; then says what came back.
    const done = backups
      .getByRole("status")
      .filter({ hasText: w("Your data is as it was on", "आपका डेटा वैसा है") });
    await expect(done).toBeVisible({ timeout: 30_000 });
    expect(await known()).not.toContain("Lunch boxes go out at eleven.");
    if (shots) await page.screenshot({ path: `${shots}/backups-back-${s.width}-${s.language}.png` });
    await expect(backups).toContainText(
      w("Made just before a backup was brought back", "एक बैकअप वापस लाने से ठीक पहले बना"),
    );

    // And back again to how it was just before.
    await done.getByRole("button", { name: w("Go back to how it was", "पहले जैसा कर दें") }).click();
    await page
      .getByRole("dialog")
      .last()
      .getByRole("button", { name: w("Go back", "वापस जाएँ") })
      .click();
    // While it starts again nothing answers; ask until it does.
    await expect
      .poll(() => known().catch(() => []), { timeout: 30_000 })
      .toContain("Lunch boxes go out at eleven.");
  });
