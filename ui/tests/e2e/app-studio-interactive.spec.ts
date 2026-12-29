import { expect, test } from "./fixtures";

test("fix a JSON draft, review and interact privately, then restore, republish and close the same link", async ({
  app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Fictional Indigo");
  await app.open(page, "/app-studio", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const tab = (name: string) => page.getByRole("radio", { name, exact: true }).click();
  await button("New app project").first().click();
  await page.getByLabel("Project name").fill("Indigo Orders");
  await button("Create project").click();
  await page.getByLabel("App title").fill("Indigo Winter");
  await tab("Blueprint JSON");
  const editor = page.getByLabel("Declarative blueprint JSON");
  const draft = JSON.parse(await editor.inputValue());
  draft.initialState.customer_note = "Private unsent field";
  draft.initialState.filter = "open";
  draft.initialState.internal = "Private marker";
  draft.blocks.find((b: { id: string }) => b.id === "boxes_counter").max = 12;
  draft.blocks.find((b: { id: string }) => b.id === "rush_toggle").label = "Express order";
  draft.checks[0].name = "Private test";
  await editor.fill(JSON.stringify(draft));
  await editor.fill("{");
  await expect(button("Save version")).toBeDisabled();
  await tab("Versions");
  await tab("Edit");
  await expect(editor).toHaveValue("{");
  await button("Return to last valid JSON").click();
  await expect(editor).toHaveValue(/Private marker/);
  await button("Save version").click();
  await expect(page.getByText("Version 2", { exact: true })).toBeVisible();
  await tab("Share app");
  await button("Review interactive version 2").click();
  const review = page.getByRole("dialog", { name: "Review an interactive app" });
  const create = review.getByRole("button", { name: "Make interactive link" });
  await expect(create).toBeDisabled();
  await review.getByText("All data readers receive").click();
  await expect(review).not.toContainText(
    /Private unsent field|Private marker|Private test|Cardamom|customer_note/,
  );
  await review.getByRole("button", { name: "Increase Order boxes" }).click();
  await review.getByRole("checkbox", { name: /I reviewed/ }).click();
  await create.click();
  const result = page.getByRole("dialog", { name: "Interactive link ready" });
  const url = await result.getByRole("textbox", { name: "Link", exact: true }).inputValue();
  const passcode = await result.getByRole("textbox", { name: "Passcode", exact: true }).inputValue();
  expect(url.startsWith(app.url + "/app-view/")).toBe(true);
  await result.getByRole("button", { name: "Done" }).click();

  // A clean browser with no login or workspace token.
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: "en-US" });
  try {
    const reader = await context.newPage();
    const requests: string[] = [];
    reader.on("request", (r) => requests.push(r.url()));
    await reader.goto(url);
    await expect(reader.locator("body")).not.toContainText("Indigo");
    const unlock = async (code: string) => {
      await reader.getByLabel(/Passcode/).fill(code);
      await reader.getByRole("button", { name: /Open app/ }).click();
    };
    await unlock("wrong");
    await expect(reader.getByRole("status")).toContainText("Check the passcode");
    await unlock(passcode);
    await expect(reader.getByRole("heading", { name: "Indigo Winter" })).toBeVisible();
    expect(await reader.content()).not.toMatch(
      /Private unsent field|Private marker|Private test|Cardamom|customer_note/,
    );
    // The exact same URL as the host still has an opaque origin and no host storage.
    expect(await reader.evaluate(() => self.origin)).toBe("null");
    expect(
      await reader.evaluate(() => {
        try {
          localStorage.getItem("fixture");
          return false;
        } catch {
          return true;
        }
      }),
    ).toBe(true);
    const count = reader.locator("output").first();
    await expect(count).toHaveText("2");
    const opens = requests.length;
    await reader.getByRole("button", { name: "Increase Order boxes" }).click();
    await expect(count).toHaveText("3");
    await reader.getByLabel("Show items").selectOption("all");
    await expect(reader.getByText(/Cardamom/)).toHaveCount(0);
    const input = reader.getByLabel("Add item to pack");
    await input.fill("<img src=/private> Tea");
    await input.press("Enter");
    await reader.getByLabel("<img src=/private> Tea").check();
    await expect(reader.locator("img")).toHaveCount(0);
    await reader.getByRole("button", { name: "Start over" }).click();
    await expect(count).toHaveText("2");
    expect(await reader.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    expect(requests).toHaveLength(opens);
    expect(requests.every((r) => r === url)).toBe(true);

    await tab("Versions");
    const row = page.getByRole("listitem").filter({ has: page.getByText("Version 1", { exact: true }) });
    await row.getByRole("button", { name: "Preview" }).click();
    await expect(page.getByText("Viewing version 1", { exact: true })).toBeVisible();
    await row.getByRole("button", { name: "Restore" }).click();
    await expect(page.getByText("Version 3", { exact: true }).first()).toBeVisible();
    await tab("Share app");
    await expect(page.getByText("The interactive link shows version 2.")).toBeVisible();
    const read = () => reader.request.post(url, { form: { passcode } });
    expect(await (await read()).text()).toContain("Indigo Winter");
    await button("Review interactive version 3").click();
    const update = page.getByRole("dialog", { name: "Update the interactive link?" });
    await update.getByRole("checkbox", { name: /I reviewed/ }).click();
    const apply = update.getByRole("button", { name: "Update interactive link" });
    await expect(apply).toBeDisabled();
    await update.getByRole("checkbox", { name: "Turn “Same-day rush” on or off" }).click();
    await expect(apply).toBeDisabled();
    expect(await (await read()).text()).toContain("Express order");
    await update.getByRole("checkbox", { name: "Change the count in “Order boxes”" }).click();
    await apply.click();
    await expect(page.getByText("The interactive link matches the saved app.")).toBeVisible();
    const changed = await (await read()).text();
    expect(changed).toContain("Indigo Orders");
    expect(changed).not.toContain("Indigo Winter");
    // Losing the project parser cannot strand a published grant. Its old reviewed copy is
    // still frozen until the owner closes the link from the independent project list.
    await app.call("files.write", { path: "App Studio/indigo-orders/app.json", text: "{" }, ws);
    await app.open(page, "/app-studio", ws);
    await button("Close interactive link").click();
    await page
      .getByRole("dialog", { name: "Close this interactive link?" })
      .getByRole("button", { name: "Close link" })
      .click();
    await expect(button("Close interactive link")).toHaveCount(0);
    expect((await read()).status()).toBe(404);
  } finally {
    await context.close();
  }
});
