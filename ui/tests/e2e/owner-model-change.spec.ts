import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Choices, ModelInfo } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

for (const language of ["en", "hi"]) {
  test("owner changes an exact model and opens its account usage in " + language, async ({ fresh, page }) => {
    const hi = language === "hi";
    const ws = await fresh.workspace("Ink Studio");
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good }, ws);
    // The loopback OpenAI fixture advertises IDs only. Seed the saved catalogue
    // with two different models sharing a display name and an account window.
    const text = "ink/blue/mini:1#lab";
    const vision = "ink/blue%2Fmini:1#lab";
    const models: ModelInfo[] = [
      { id: "paper", name: "Paper", is_default: true, capabilities: {} },
      { id: text, name: "Brush", capabilities: { images: false } },
      { id: vision, name: "Brush", capabilities: { images: true }, context_window: 8192 },
    ];
    const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
    try {
      const now = Date.now();
      db.exec("PRAGMA busy_timeout=5000");
      db.prepare("UPDATE providers SET account=?, models=?, checked_at=?, limits=? WHERE id='openai'").run(
        "Ira",
        JSON.stringify(models),
        now,
        JSON.stringify([
          { name: "Weekly", window_minutes: 10080, used_percent: 37, resets_at: now + 3600000 },
        ]),
      );
    } finally {
      db.close();
    }
    const requests = fresh.ai.seen.length;
    const saved = async () => ((await fresh.call("providers.choices", {}, ws)) as Choices).default;
    const before = await saved();
    await page.setViewportSize({ width: hi ? 390 : 1280, height: 900 });
    await page.addInitScript(
      (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language })),
      language,
    );
    await fresh.open(page, "/settings/ai?show=default-ai", ws);
    const usual = page.locator("#setting-default-ai");
    const picker = usual.getByRole("combobox", { name: hi ? "मॉडल" : "Model", exact: true });
    const organise = usual.getByRole("button", {
      name: hi ? "OpenAI के मॉडल व्यवस्थित करें" : "Organise models for OpenAI",
      exact: true,
    });
    const dialog = page.getByRole("dialog", { name: hi ? "OpenAI के मॉडल" : "Models for OpenAI" });
    const visibility = (id: string) =>
      dialog.getByRole("switch", { name: hi ? id + " दिखाएँ" : "Show " + id, exact: true });
    const done = dialog.getByRole("button", { name: hi ? "हो गया" : "Done", exact: true });
    const option = (id: string) => page.getByRole("option", { name: "Brush · " + id, exact: true });
    await organise.click();
    await expect(dialog).toContainText("Ink Studio");
    await expect(visibility("paper")).toBeDisabled();
    const images = dialog.getByRole("checkbox", {
      name: hi ? "सिर्फ़ तस्वीरें पढ़ने वाले मॉडल" : "Only models that read images",
    });
    await images.check();
    await expect(visibility(text)).toHaveCount(0);
    await expect(visibility(vision)).toBeChecked();
    await images.uncheck();
    await visibility(text).press("Space");
    await expect(visibility(text)).not.toBeChecked();
    await done.click();
    expect(await saved()).toEqual(before);
    await picker.click();
    await expect(option(text)).toHaveCount(0);
    await option(vision).click();
    await expect.poll(saved).toMatchObject({ provider_id: "openai", model: vision });
    await page.reload();
    await expect(picker).toHaveText("Brush · " + vision);
    await expect(usual).toContainText(hi ? "तस्वीरें पढ़ता है" : "Reads images");
    await organise.click();
    await expect(visibility(text)).not.toBeChecked();
    await dialog.getByRole("button", { name: hi ? "मॉडल सूची रीसेट करें" : "Reset model list" }).click();
    await expect(visibility(text)).toBeChecked();
    await done.click();
    expect(await saved()).toMatchObject({ provider_id: "openai", model: vision });
    await picker.click();
    await option(text).click();
    await expect.poll(saved).toMatchObject({ provider_id: "openai", model: text });
    await expect(usual).toContainText(hi ? "तस्वीरें पढ़ने की सुविधा दर्ज नहीं है" : "Image support not listed");
    await page
      .getByRole("link", {
        name: hi ? "OpenAI · Ira का इस्तेमाल देखें" : "View usage for OpenAI · Ira",
        exact: true,
      })
      .click();
    const plans = page.getByRole("region", { name: hi ? "प्लान की सीमाएँ" : "Plan limits" });
    await expect(plans).toContainText("OpenAI · Ira");
    await expect(plans.getByRole("meter")).toHaveAttribute("aria-valuenow", "63");
    expect(new URL(page.url()).searchParams.get("provider")).toBe("openai");
    expect(fresh.ai.seen).toHaveLength(requests);
  });
}
