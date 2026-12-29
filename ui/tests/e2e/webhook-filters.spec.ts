import type { WebRoutine } from "../../src/contracts";
import { test, expect } from "./fixtures";

test.use({ trace: "off" });

for (const hi of [false, true]) {
  test(`check signed enquiry filters before activation in ${hi ? "Hindi at 390px" : "English"}`, async ({
    app,
    page,
    context,
  }, info) => {
    if (hi) {
      await page.setViewportSize({ width: 390, height: 844 });
      await context.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    const ws = await app.workspace("Sample shop");
    await app.open(page, "/routines?show=apps", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button(hi ? "दूसरे ऐप से शुरू करें" : "Start from another app").click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel(hi ? "नियमित काम का नाम" : "Routine name").fill("Enquiries");
    await dialog.getByLabel(hi ? "एजेंट क्या करे?" : "What should the agent do?").fill("Summarise the enquiry.");
    const add = button(hi ? "फ़िल्टर जोड़ें" : "Add filter");
    await add.click();
    await dialog.getByLabel(hi ? "मिलान का टेक्स्ट" : "Matches text").fill("lead.created");
    const rule = async (path: string, kind: string) => {
      await add.click();
      await dialog
        .getByLabel(hi ? "घटना का फ़ील्ड" : "Event field")
        .last()
        .fill(path);
      await dialog
        .getByRole("combobox", { name: hi ? "मिलान का प्रकार" : "Match as" })
        .last()
        .click();
      await page.getByRole("option", { name: kind, exact: true }).click();
    };
    const save = button(hi ? "मसौदा सहेजें" : "Save draft");
    await rule("/items/0/units~1box", hi ? "संख्या" : "Number");
    const count = dialog.getByLabel(hi ? "मिलान की संख्या" : "Matches number");
    await count.fill("2.");
    await expect(save).toBeDisabled();
    await count.fill("2");
    await rule("/items/0/~0paid", hi ? "नहीं (false)" : "No (false)");
    await rule("lead.previous", hi ? "खाली (null)" : "Empty (null)");
    await dialog
      .getByRole("combobox", {
        name: hi ? "ऐप अपनी पहचान कैसे बताता है?" : "How does the app confirm its identity?",
      })
      .click();
    await page.getByRole("option", { name: hi ? /हर बार हस्ताक्षर करके/ : /Signs each call/ }).click();
    await save.click();
    await dialog.getByText(hi ? "फ़िल्टर आज़माएँ" : "Try the filters", { exact: true }).click();
    const sample = dialog.getByLabel(hi ? "घटना का उदाहरण (JSON)" : "Example event (JSON)");
    const check = button(hi ? "उदाहरण जाँचें" : "Check example");
    const match = dialog.getByText(
      hi ? "उदाहरण मेल खाता है। नियमित काम नहीं चला।" : "This example matches. No routine ran.",
    );
    const body = JSON.parse(await sample.inputValue());
    expect(body).toMatchObject({
      type: "lead.created",
      items: [{ "units/box": 2, "~paid": false }],
      lead: { previous: null },
    });
    await check.click();
    await expect(match).toBeVisible();
    delete body.lead.previous;
    await sample.fill(JSON.stringify(body));
    await expect(match).toHaveCount(0);
    await check.click();
    await expect(
      dialog.getByText(hi ? /lead.previous फ़ील्ड नहीं मिला/ : /lead.previous is missing/),
    ).toBeVisible();
    body.lead.previous = null;
    body.items[0]["units/box"] = "2";
    await sample.fill(JSON.stringify(body));
    await check.click();
    await expect(
      dialog.getByText(hi ? /का मान और उसका प्रकार जाँचें/ : /Check the value and type/),
    ).toBeVisible();
    await button(hi ? "मूल उदाहरण वापस लाएँ" : "Restore example").click();
    await check.click();
    await expect(match).toBeVisible();
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("preview.png"), animations: "disabled" });
    const [routine] = (await app.call("routines.webhooks", {}, ws)) as WebRoutine[];
    expect(routine).toMatchObject({
      enabled: false,
      configured: false,
      last_at: null,
      draft: {
        check: "signature",
        only: [
          { path: "type", equals: "lead.created" },
          { path: "/items/0/units~1box", equals: 2 },
          { path: "/items/0/~0paid", equals: false },
          { path: "lead.previous", equals: null },
        ],
      },
    });
    expect(await app.call("workflows.runs", { workflow_id: routine!.id }, ws)).toMatchObject({ runs: [] });
  });
}
