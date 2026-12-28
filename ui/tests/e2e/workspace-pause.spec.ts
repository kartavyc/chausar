import type { WorkspacePause } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const language of ["en", "hi"] as const) {
  test(`an owner cancels, pauses and resumes just one workspace after a reload (${language})`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace("Courier");
    const other = await app.workspace("Studio");
    const state = async (id: string) => (await app.call("workspaces.pause_status", {}, id)) as WorkspacePause;
    const click = async (en: string, hi: string) =>
      page.getByRole("button", { name: language === "hi" ? hi : en, exact: true }).click();
    await page.addInitScript((lang) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: lang }));
    }, language);
    await app.open(page, "/settings/data", ws);
    const original = await state(ws);
    await click("Pause workspace", "कार्यक्षेत्र को विराम दें");
    await click("Cancel", "रद्द करें");
    expect((await state(ws)).revision).toBe(original.revision);
    await click("Pause workspace", "कार्यक्षेत्र को विराम दें");
    await click("Confirm pause", "रोकने की पुष्टि करें");
    await expect.poll(async () => (await state(ws)).hold?.why).toBe("operator");
    expect((await state(other)).hold).toBeFalsy();
    await app.open(page, "/", ws);
    await page.reload();
    await click("Review pause", "विराम की जानकारी देखें");
    await click("Resume workspace", "कार्यक्षेत्र फिर शुरू करें");
    await click("Confirm resume", "फिर शुरू करने की पुष्टि करें");
    await expect.poll(async () => (await state(ws)).hold).toBeFalsy();
    await page.reload();
    await expect(
      page.getByRole("button", {
        name: language === "hi" ? "कार्यक्षेत्र को विराम दें" : "Pause workspace",
        exact: true,
      }),
    ).toBeVisible();
  });
}
