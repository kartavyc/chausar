import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

type Skill = {
  id: string;
  name: string;
  proposed?: { version: number } | null;
  current?: { version: number } | null;
};

const hindi = async (page: import("@playwright/test").Page) =>
  page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });

async function propose(page: import("@playwright/test").Page, words: string) {
  const prompt = page.getByRole("textbox", { name: "Ask Chausar to do something" });
  await prompt.fill(words);
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await prompt.press("Enter");
}

test("a newer version an agent proposes is read against the one in use, reworded and accepted", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Sweets");
  await app.call(
    "skills.save",
    {
      name: "pack-orders",
      description: "Pack a sweet order",
      body: "1. Line the box with paper.\n2. Tape the top.",
    },
    ws,
  );
  await app.open(page, "/", ws);
  await propose(page, "Please pack orders better from now on");
  await expect
    .poll(
      async () =>
        ((await app.call("skills.list", {}, ws)) as Skill[]).find((s) => s.proposed)?.proposed?.version,
    )
    .toBe(2);
  const lead = ((await app.call("agents.list", {}, ws)) as { id: string; name: string }[]).find(
    (a) => a.name === "Chausar",
  );
  await page.goto(`${app.url}/agents/${lead?.id}?tab=may`);
  const waiting = page.getByRole("region", { name: "Skills waiting for you" });
  await expect(waiting.getByText("Chausar (agent) proposes version 2")).toBeVisible();
  await waiting.getByRole("button", { name: "Read and decide" }).click();
  const w = page.getByRole("dialog", { name: "pack-orders" });
  await expect(w.getByText("Two boxes broke last week because only the top was taped.")).toBeVisible();
  // What changed against version 1: a line taken out, lines added.
  const changes = w.getByRole("list", { name: "Changes" });
  await expect(changes.getByRole("listitem").filter({ hasText: "Tape the top." })).toHaveClass(
    /line-through/,
  );
  await expect(changes.getByRole("listitem").filter({ hasText: "Tape every side twice." })).toBeVisible();
  await expect(w.getByRole("button", { name: "Open the work" })).toBeVisible();
  if (process.env.OUT) await w.screenshot({ path: `${process.env.OUT}/skill-proposal-1440-en.png` });
  if (process.env.OUT) {
    await page.emulateMedia({ colorScheme: "dark" });
    await page.setViewportSize({ width: 390, height: 844 });
    await w.screenshot({ path: `${process.env.OUT}/skill-proposal-390-dark.png` });
    await page.emulateMedia({ colorScheme: "light" });
    await page.setViewportSize({ width: 1440, height: 900 });
  }

  // Someone else changes it while it is open: the yes is refused, and the new text is shown first.
  const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare(
    "UPDATE skill_versions SET version=3, body=body || ?2 WHERE state='proposed' AND workspace_id=?1",
  ).run(ws, "\n4. Write the address on two sides.");
  db.close();
  await w.getByRole("button", { name: "Reword it first" }).click();
  await w.getByLabel("What it is for").fill("Pack a sweet order so nothing breaks");
  await w.getByRole("button", { name: "Accept as reworded" }).click();
  await expect(w.getByRole("alert")).toContainText("It changed after you read it.");
  await expect(w.getByRole("button", { name: /^Accept/ })).toBeDisabled();
  await expect(w.getByText("Write the address on two sides.")).toBeVisible();
  let skill = ((await app.call("skills.list", {}, ws)) as Skill[]).find((s) => s.name === "pack-orders");
  expect(skill?.current?.version).toBe(1);
  await w.getByRole("button", { name: "I have read version 3" }).click();
  await w.getByRole("button", { name: "Reword it first" }).click();
  await w.getByLabel("What it is for").fill("Pack a sweet order so nothing breaks");
  await w.getByRole("button", { name: "Accept as reworded" }).click();
  await expect(w).toBeHidden();
  skill = ((await app.call("skills.list", {}, ws)) as Skill[]).find((s) => s.name === "pack-orders");
  expect(skill?.proposed ?? null).toBeNull();
  const now = (await app.call("skills.get", { id: skill?.id }, ws)) as { description: string };
  expect(now.description).toBe("Pack a sweet order so nothing breaks");

  // Going back to version 1.
  // The workspace also has the skills Chausar brings, so this one is picked by its name.
  const read = page
    .getByRole("listitem")
    .filter({ hasText: "pack-orders" })
    .getByRole("button", { name: "Read" });
  await expect(read).toHaveCount(1); // the proposal just accepted has left the list
  await read.click();
  const again = page.getByRole("dialog", { name: "pack-orders" });
  const v1 = again
    .getByRole("region", { name: "Versions" })
    .getByRole("listitem")
    .filter({ hasText: "Version 1" });
  await v1.getByRole("button", { name: "Go back to this one" }).click();
  await expect(v1.getByText("In use")).toBeVisible();
});

for (const [language, width] of [
  ["en", 1440],
  ["hi", 390],
] as const)
  test(`a new skill waits on Home and can be turned down with a reason (${language}, ${width})`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace(`Moti Stores ${language}`);
    await app.open(page, "/", ws);
    await propose(page, "Please keep a stock count");
    await expect
      .poll(async () => ((await app.call("skills.list", {}, ws)) as Skill[]).filter((s) => s.proposed).length)
      .toBe(1);
    if (language === "hi") await hindi(page);
    await page.setViewportSize({ width, height: 900 });
    await page.goto(`${app.url}/`);
    const main = page.getByRole("main");
    await expect(main.getByRole("heading", { level: 2 }).first()).toHaveText(
      language === "en" ? "One thing needs you" : "एक काम को आपकी ज़रूरत है",
    );
    const waiting = main.getByRole("region", { name: language === "en" ? "Skills waiting for you" : /स्किल/ });
    await waiting.getByRole("button").first().click();
    const w = page.getByRole("dialog", { name: "count-stock" });
    await expect(w.getByText("We ran out of boxes twice.")).toBeVisible();
    await expect(w.getByText("Write the numbers in the stock sheet.")).toBeVisible();
    if (process.env.OUT)
      await w.screenshot({ path: `${process.env.OUT}/skill-new-${width}-${language}.png` });
    await w.getByRole("button", { name: language === "en" ? "Turn down" : "नामंज़ूर करें" }).click();
    await w.getByRole("textbox").fill("We count on Sundays only.");
    await w.getByRole("button", { name: language === "en" ? "Turn it down" : "मना कर दें" }).click();
    await expect(w).toBeHidden();
    const left = (await app.call("skills.list", {}, ws)) as Skill[];
    expect(left.filter((s) => s.proposed)).toEqual([]);
    await expect(waiting).toBeHidden();
  });
