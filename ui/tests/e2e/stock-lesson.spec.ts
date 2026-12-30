import type { Page } from "@playwright/test";
import type { Skill, WorkflowsList } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

test.use({ trace: "off", screenshot: "off", video: "off" });

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const open = async (page: Page, hi = false, desktop = false) => {
  await button(page, hi ? "टूल" : desktop ? "More actions" : "Tools").click();
  await page.getByRole("menuitem", { name: hi ? "कोई काम सिखाएँ" : "Teach a task", exact: true }).click();
};
const drafts = async (app: Stage, ws: string) =>
  ((await app.call("skills.list", {}, ws)) as Skill[]).filter((s) => s.origin === "browser-lesson");

async function untouched(app: Stage, ws: string) {
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(await app.call("browser.recordings", {}, ws)).toEqual([]);
  expect(((await app.call("workflows.list", {}, ws)) as WorkflowsList).workflows).toEqual([]);
  expect(app.ai.seen).toHaveLength(0);
}

for (const hi of [false, true]) {
  test(`print shop owner corrects a demonstration, rehearses a saved draft and returns to chat (${hi ? "hi" : "en"})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Peacock Sample Press");
    const other = await app.workspace("Fictional Bindery");
    if (hi) {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    } else {
      // Exercise the desktop plus menu in the browser without a native shell.
      await page.addInitScript(
        ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
        { url: app.url, token: app.token },
      );
    }
    await app.open(page, "/chat/new", ws);
    const chat = page.getByRole("main").getByRole("textbox").first();
    const keep = hi ? "मेरे शब्द" : "Keep my words";
    await chat.fill(keep);
    const click = (en: string, hindi: string) => button(page, hi ? hindi : en).click();
    const dialog = page.getByRole("dialog");
    await open(page, hi, !hi);
    await click("Start demonstration", "सिखाना शुरू करें");
    await click("Open order 104", "ऑर्डर 104 खोलें");
    await click("A3 · Total stock · 200", "A3 · कुल स्टॉक · 200");
    await expect(dialog.getByRole("alert")).toContainText(hi ? "मेल नहीं खाता" : "does not match");
    await expect(button(page, hi ? "रोकें और बदलें" : "Stop and edit")).toBeDisabled();
    await click("A4 · Total stock · 150", "A4 · कुल स्टॉक · 150");
    await click("Show the balance", "बचा स्टॉक दिखाएँ");
    await click("Stop and edit", "रोकें और बदलें");
    await expect(dialog).toContainText(hi ? "30 शीट बचीं" : "30 sheets left");
    await click("Review lesson", "पाठ जाँचें");
    await expect(dialog).toContainText(hi ? "आरक्षित शीट समेत" : "including reserved stock");
    await click("Edit steps", "चरण बदलें");
    await dialog.getByRole("combobox", { name: /^2\./ }).click();
    await page.getByRole("option", { name: hi ? "गैर-आरक्षित" : "Unreserved" }).click();
    await expect(dialog).toContainText(hi ? "20 शीट कम हैं" : "Short by 20 sheets");
    await click("Review lesson", "पाठ जाँचें");
    const correction = hi ? "कुल स्टॉक से आरक्षित शीट घटाएँ।" : "Subtract reserved sheets from total stock.";
    await expect(dialog).toContainText(correction);
    await expect(dialog).toContainText("Peacock Sample Press");
    expect(await drafts(app, ws)).toEqual([]);
    await click("Propose a skill", "कौशल का प्रस्ताव दें");
    const rehearse = button(page, hi ? "इस ऑर्डर पर अभ्यास करें" : "Rehearse with this order");
    await expect(rehearse).toBeVisible();
    const [skill] = await drafts(app, ws);
    expect(skill).toMatchObject({
      workspace_id: ws,
      state: "draft",
      proposed: { version: 1, state: "proposed", files: [] },
    });
    expect(skill!.current ?? null).toBeNull();
    const body = skill!.proposed!.body;
    expect(body).toContain(correction);
    expect(body).not.toContain(keep);
    expect(body).not.toContain("A3");
    expect(await drafts(app, other)).toEqual([]);
    await rehearse.click();
    const outcome = hi
      ? "A5 · 115 गिनीं · 80 माँगी गईं · 35 शीट बचीं"
      : "A5 · 115 counted · 80 requested · 35 sheets left";
    await expect(dialog).toContainText(outcome);
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await click("Adapt in chat", "चैट में ढालें");
    await expect(dialog).toHaveCount(0);
    await expect(chat).toBeFocused();
    const draft = await chat.inputValue();
    expect(draft.startsWith(keep + "\n\n")).toBe(true);
    expect(draft.endsWith(body)).toBe(true);
    await page.reload();
    await expect(chat).toHaveValue(draft);
    await open(page, hi, !hi);
    await click("Rehearse a stock check", "स्टॉक की जाँच का अभ्यास करें");
    await expect(dialog).not.toContainText(outcome);
    await rehearse.click();
    await expect(dialog).toContainText(outcome);
    const picker = dialog.getByRole("combobox", { name: hi ? "नमूना ऑर्डर" : "Sample order" });
    await picker.click();
    await page.getByRole("option", { name: /A4/ }).click();
    await expect(dialog).not.toContainText(outcome);
    await rehearse.click();
    await expect(dialog).toContainText(hi ? "15 शीट कम हैं" : "Short by 15 sheets");
    await picker.click();
    await page.getByRole("option", { name: /A2/ }).click();
    await rehearse.click();
    await expect(dialog).toContainText(
      hi ? "मालिक से काग़ज़ का आकार पूछें।" : "Check the paper size with the owner.",
    );
    expect(await drafts(app, ws)).toEqual([skill]);
    await untouched(app, ws);
  });
}

test("discard and interrupted capture leave no steps or skill", async ({ app, page }) => {
  const ws = await app.workspace("Pine Print Shop");
  await app.open(page, "/chat/new", ws);
  await open(page);
  await page.getByLabel("Lesson name").fill("Keep my typed example");
  await button(page, "Start demonstration").click();
  await button(page, "Open order 104").click();
  await button(page, "Discard steps").click();
  await expect(page.getByLabel("Lesson name")).toHaveValue("Keep my typed example");
  await button(page, "Start demonstration").click();
  await expect(page.getByRole("dialog")).toContainText("0 of 3 steps");
  await button(page, "Open order 104").click();
  await button(page, "A4 · Unreserved · 100").click();
  await page.reload();
  await open(page);
  await button(page, "Start demonstration").click();
  await expect(page.getByRole("dialog")).toContainText("0 of 3 steps");
  await page.keyboard.press("Escape");
  await expect(button(page, "Start demonstration")).toBeVisible();
  expect(await drafts(app, ws)).toEqual([]);
  await untouched(app, ws);
});

test("a paired member cannot teach a demonstration or propose a lesson", async ({ app, page }) => {
  const ws = await app.workspace("Sample Print Counter");
  const member = await pairMember(app, ws);
  await page.goto(app.url + "/#token=" + member.token);
  await expect(page.getByRole("main")).toBeVisible();
  await page.goto(app.url + "/chat/new");
  await button(page, "Tools").click();
  await expect(page.getByRole("menu")).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Teach a task" })).toHaveCount(0);
  await expect(
    member.call(
      "skills.propose_lesson",
      { name: "Check paper stock", description: "Read a sample", body: "Compare quantities." },
      ws,
    ),
  ).rejects.toThrow();
  expect(await drafts(app, ws)).toEqual([]);
});

test("a withdrawn lesson in an existing chat cannot be rehearsed from a stale review", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Cloud Paper Works");
  const { id } = (await app.call("conversations.create", { title: "Stockroom" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  await open(page);
  for (const name of [
    "Start demonstration",
    "Open order 104",
    "A4 · Unreserved · 100",
    "Show only the shortage",
    "Stop and edit",
    "Review lesson",
    "Propose a skill",
  ]) {
    await button(page, name).click();
  }
  const rehearse = button(page, "Rehearse with this order");
  await expect(rehearse).toBeVisible();
  const [skill] = await drafts(app, ws);
  const other = await app.workspace("Cedar Bindery");
  const second = await page.context().newPage();
  await app.open(second, "/chat/new", other);
  await open(second);
  await button(second, "Rehearse a stock check").click();
  await expect(second.getByRole("dialog")).toContainText("No matching draft lessons yet.");
  await second.close();
  await app.call("skills.reject", { id: skill!.id }, ws);
  await rehearse.click();
  await expect(page.getByRole("dialog")).toContainText("The draft changed.");
  await expect(page.getByRole("dialog")).not.toContainText("No shortage");
  await button(page, "Done").click();
  await button(page, "Rehearse a stock check").click();
  await expect(page.getByRole("dialog")).toContainText("No matching draft lessons yet.");
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(app.ai.seen).toHaveLength(0);
});
