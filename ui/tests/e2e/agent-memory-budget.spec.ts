import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./fixtures";
import type { Agent, MemoryBudget } from "../../src/contracts";

for (const width of [1280, 390]) {
  test("an owner can limit new memories and keep prior notes at " + width, async ({ app, page }, info) => {
    const hi = width === 390;
    const w = (en: string, hindi: string) => (hi ? hindi : en);
    const ws = await app.workspace("Studio " + width);
    const agent = (await app.call("agents.create", { name: "Reva" }, ws)) as Agent;
    const second = (await app.call("agents.create", { name: "Nila" }, ws)) as Agent;
    const summary = (id: string) => app.call("memory.budget", { agent_id: id }, ws) as Promise<MemoryBudget>;
    await page.setViewportSize({ width, height: hi ? 844 : 790 });
    await page.emulateMedia({ colorScheme: hi ? "dark" : "light", reducedMotion: "reduce" });
    if (hi)
      await page.addInitScript(() => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
      });
    await app.open(page, "/agents/" + agent.id + "?tab=knows", ws);
    const add = page.getByRole("button", { name: w("Add private note", "निजी नोट जोड़ें") });
    const note = w("Offer trial classes on Friday mornings.", "शुक्रवार सुबह पहली कक्षा मुफ़्त रखें।");
    const modal = page.getByRole("dialog");
    await add.click();
    await modal.getByRole("textbox").fill(note);
    await modal.getByRole("button", { name: w("Save private note", "निजी नोट सहेजें") }).click();
    await expect(page.getByText(note, { exact: true })).toBeVisible();
    await page.getByRole("button", { name: w("Set limit", "सीमा तय करें") }).click();
    const save = modal.getByRole("button", { name: w("Save limit", "सीमा सहेजें") });
    await modal.getByRole("checkbox").click();
    await modal.getByRole("textbox").fill("1.2");
    await expect(save).toBeDisabled();
    await modal.getByRole("textbox").fill("1");
    await expect(
      modal.getByText(w("All 1 saved notes will stay.", "सभी 1 नोट सहेजे रहेंगे।"), { exact: false }),
    ).toBeVisible();
    await page.screenshot({ path: info.outputPath("limit-" + width + ".png") });
    await save.click();
    await expect(add).toBeDisabled();
    const bring = page.getByRole("button", { name: w("Bring in notes", "नोट लाएँ") });
    await expect(bring).toBeDisabled();
    await expect(bring).toHaveAccessibleDescription(/New notes are paused|नए नोट/);
    await expect(add).toHaveAccessibleDescription(/New notes are paused|नए नोट/);
    await expect.poll(() => summary(agent.id)).toMatchObject({ retained: 1, limit: 1, private: 1 });
    await page.reload();
    await expect(add).toBeDisabled();
    await expect(page.getByText(note, { exact: true })).toBeVisible();
    await page.screenshot({ path: info.outputPath("memory-" + width + ".png") });
    const check = await new AxeBuilder({ page })
      .include('section[aria-label="' + w("Saved notes", "सहेजे हुए नोट") + '"]')
      .analyze();
    expect(check.violations.map((v) => v.id)).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.getByRole("button", { name: w("Review counted notes", "गिने गए नोट देखें") }).click();
    await page.getByText(note, { exact: true }).click();
    await expect(modal.getByText(note, { exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: w("Edit limit", "सीमा बदलें") }).click();
    await modal.getByRole("textbox").fill("3");
    await app.call("memory.set_budget", { agent_id: agent.id, previous: 1, limit: 0 }, ws);
    await expect(modal.getByRole("alert")).toBeVisible();
    await expect(save).toBeDisabled();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: w("Edit limit", "सीमा बदलें") }).click();
    await modal.getByRole("checkbox").click();
    await save.click();
    await expect(add).toBeEnabled();

    await page
      .getByRole("button", { name: w("Edit workspace character limits", "वर्कस्पेस में अक्षरों की सीमाएँ बदलें") })
      .click();
    const savedChars = modal.getByRole("textbox", {
      name: w("Characters per saved note", "हर सहेजे गए नोट में अक्षर"),
    });
    const recallChars = modal.getByRole("textbox", {
      name: w("Characters automatically recalled per reply", "हर जवाब में अपने आप याद किए गए अक्षर"),
    });
    await expect(savedChars).toHaveValue("2000");
    await expect(recallChars).toHaveValue("4000");
    const saveLengths = modal.getByRole("button", { name: w("Save limits", "सीमाएँ सहेजें") });
    await savedChars.fill("0");
    await expect(saveLengths).toBeDisabled();
    await savedChars.fill("6");
    await recallChars.fill("0");
    await saveLengths.click();
    const recallOff = page.getByText(w("Automatic recall is off", "नोट अपने आप याद करने की सुविधा बंद है"));
    await expect(recallOff).toBeVisible();
    await expect(page.getByText(note, { exact: true })).toBeVisible();
    await add.click();
    await modal.getByRole("textbox").fill("💠💠💠💠💠💠💠");
    const saveNote = modal.getByRole("button", { name: w("Save private note", "निजी नोट सहेजें") });
    await expect(saveNote).toBeDisabled();
    await modal.getByRole("textbox").fill("💠💠💠💠💠💠");
    await expect(saveNote).toBeEnabled();
    await page.keyboard.press("Escape");
    expect(await summary(second.id)).toMatchObject({ retained: 0, limit: null });
    await page.goto(app.url + "/agents/" + second.id + "?tab=knows");
    await expect(add).toBeVisible();
    await expect(recallOff).toBeVisible();
    await expect(page.getByText(note, { exact: true })).toHaveCount(0);
  });
}
