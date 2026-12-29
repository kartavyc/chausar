import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";

const csvLog = [
  "\uFEFFQuestion,Assistant,Answer,Citations,Date,Run",
  '"Best dental clinic in Pune",ChatGPT,"SmileCare Pune and Crest Dental are often recommended for family care in Pune.","https://punehealth.test/top-dentists https://smilecare.test/pune",2026-12-20,Run 1',
  '"Best dental clinic in Pune",Perplexity,"SmileCare Pune ranks highly on local clinic guides.","https://punehealth.test/top-dentists",2026-12-20,Run 2',
  '"Root canal specialist in Pune",ChatGPT,"Sharma Dental offers root canals in Pune, though listings say it is closed on Sundays.","https://sharmadental.test/root-canal",2026-12-20,Run 1',
].join("\r\n");

test("imports and pastes saved AI answers, flags disputed facts, exports CSV and Markdown with zero network leaks", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Sharma Dental Clinic");
  await app.call(
    "content.brand_save",
    { kit: { name: "Sharma Dental", website: "https://sharmadental.test" } },
    ws,
  );

  const leaks: string[] = [];
  await page.route(/^https?:\/\//, (route) => {
    const request = route.request();
    const url = request.url();
    if (
      new URL(url).origin !== new URL(app.url).origin ||
      /sharmadental\.test|smilecare\.test|punehealth\.test/.test(url) ||
      /smilecare\.test|punehealth\.test/.test(request.postData() ?? "")
    ) {
      leaks.push(url);
      return route.abort();
    }
    return route.continue();
  });
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (/smilecare\.test|punehealth\.test/.test(String(payload))) leaks.push("socket");
    }),
  );

  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "More tools" }).click();
  await page.getByRole("button", { name: "AI answer visibility", exact: true }).click();
  await expect(page).toHaveURL(/\/content\/visibility(?:[?#]|$)/);

  // Fill from existing Content brand kit
  await page.getByRole("button", { name: "Sharma Dental", exact: true }).click();
  await expect(page.getByLabel("Business name")).toHaveValue("Sharma Dental");
  await expect(page.getByLabel("Your website")).toHaveValue("https://sharmadental.test");

  await page.getByLabel("Alternate names").fill("शर्मा डेंटल");
  await page.getByLabel("Competitors").fill("SmileCare Pune | smilecare.test\nCrest Dental");
  await page.getByLabel("Key facts to check").fill("Pune, Open Sunday");

  // Import CSV file of saved answers
  await page.getByLabel("Import saved answers file", { exact: true }).setInputFiles({
    name: "saved-answers.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(csvLog),
  });
  await expect(page.getByText("saved-answers.csv")).toBeVisible();

  // Paste an additional saved Hindi answer using Reuse question
  await page.getByRole("button", { name: "Root canal specialist in Pune", exact: true }).click();
  await page.getByLabel("AI assistant").selectOption("Gemini");
  await page.getByLabel("Date or run note").fill("2026-12-21 · Run 2");
  await page
    .getByLabel("Saved answer text")
    .fill("पुणे में शर्मा डेंटल और Crest Dental रूट कैनाल के लिए जाने जाते हैं। https://sharmadental.test/fees");
  await page.getByRole("button", { name: "Add saved answer", exact: true }).click();
  await expect(page.getByText("4 saved answers ready")).toBeVisible();

  await page.getByRole("button", { name: "Review visibility", exact: true }).click();

  // Verify summary and question comparison
  await expect(page.getByText("2 / 4 (50%)")).toBeVisible();
  await expect(page.getByText("2 / 4", { exact: true })).toBeVisible();
  const rootCanalCard = page.getByRole("article").filter({ hasText: "Root canal specialist in Pune" });
  const bestClinicCard = page.getByRole("article").filter({ hasText: "Best dental clinic in Pune" });
  await expect(bestClinicCard).toContainText("Competitors named, not you");
  await expect(bestClinicCard).toContainText("SmileCare Pune (2/2)");
  await expect(bestClinicCard).toContainText("https://punehealth.test/top-dentists");
  await expect(rootCanalCard).toContainText("Missing expected facts in this answer: Open Sunday");

  // Flag a disputed fact on the ChatGPT answer
  await rootCanalCard.getByRole("button", { name: "Flag fact", exact: true }).first().click();
  await rootCanalCard.getByLabel("What the answer stated wrongly").fill("Says clinic is closed on Sundays");
  await rootCanalCard.getByLabel("Verified fact").fill("Open Sunday 10 am to 4 pm");
  await rootCanalCard.getByLabel("Page or listing to update").fill("https://sharmadental.test/hours");
  await rootCanalCard.getByRole("button", { name: "Save flag", exact: true }).click();
  await expect(rootCanalCard).toContainText("Disputed fact flagged");
  await expect(rootCanalCard).toContainText("Open Sunday 10 am to 4 pm");

  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.screenshot({ path: info.outputPath("ai-visibility-1440.png") });

  // Narrow screen check (390px) with zero horizontal overflow
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(bestClinicCard).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.screenshot({ path: info.outputPath("ai-visibility-390.png") });
  await page.setViewportSize({ width: 1440, height: 900 });

  // Keyboard arrow navigation on Segmented review tabs -> Citations -> Action plan
  const byQuestionTab = page.getByRole("radio", { name: "By question", exact: true });
  await byQuestionTab.focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "Citations", exact: true })).toBeChecked();
  await expect(page.getByRole("article").filter({ hasText: "punehealth.test" })).toContainText(
    "2 competitor-only",
  );
  await expect(page.getByRole("button", { name: "Open SEO link review", exact: true })).toBeVisible();

  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "Action plan", exact: true })).toBeChecked();

  // Verify validation when a selected action's title is cleared
  const disputedAction = page.getByRole("article").filter({ hasText: "Says clinic is closed on Sundays" });
  const titleInput = disputedAction.getByLabel("Action");
  const originalTitle = await titleInput.inputValue();
  await titleInput.fill("");
  const downloadCsv = page.getByRole("button", { name: "Download CSV plan", exact: true });
  await expect(downloadCsv).toBeDisabled();
  await page.getByRole("button", { name: "Show missing text", exact: true }).click();
  await expect(titleInput).toBeFocused();
  await titleInput.fill(originalTitle);
  await disputedAction.getByLabel("Next step").fill("=2+3 update hours on site");
  await page.getByRole("checkbox", { name: "Selected only" }).uncheck();
  await expect(downloadCsv).toBeEnabled();

  // Export CSV and Markdown report
  const waitCsv = page.waitForEvent("download");
  await downloadCsv.click();
  const csvDownload = await waitCsv;
  expect(csvDownload.suggestedFilename()).toBe("Chausar-ai-visibility-plan.csv");
  const csvContent = await readFile(await csvDownload.path(), "utf8");
  expect(csvContent).toContain("Says clinic is closed on Sundays");
  expect(csvContent).toContain('"\'=2+3 update hours on site"');
  expect(csvContent).toContain("https://punehealth.test/top-dentists");

  const waitMd = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download report", exact: true }).click();
  const mdDownload = await waitMd;
  expect(mdDownload.suggestedFilename()).toBe("Chausar-ai-visibility-report.md");
  const mdContent = await readFile(await mdDownload.path(), "utf8");
  expect(mdContent).toContain("# AI answer visibility report: Sharma Dental");
  expect(mdContent).toContain("Method note:");
  expect(mdContent).toContain("Says clinic is closed on Sundays -> Open Sunday 10 am to 4 pm");

  // Verify narrow screen has zero horizontal overflow on Action plan as well
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.setViewportSize({ width: 1440, height: 900 });

  // Edit setup and Return to review keeps the current flags intact
  await page.getByRole("button", { name: "Edit setup and answers", exact: true }).click();
  await page.getByRole("button", { name: "Return to review", exact: true }).click();
  await expect(page.getByText("1 disputed")).toBeVisible();

  expect(leaks).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});

test("supports Hindi interface, JSON import and switching between AI answer visibility and SEO link review", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Anand Advisory");
  await page.addInitScript(() => {
    const raw = localStorage.getItem("chausar.prefs");
    const prefs = raw ? (JSON.parse(raw) as Record<string, unknown>) : {};
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await app.open(page, "/content/visibility", ws);
  await expect(page.getByRole("heading", { name: "AI जवाब दृश्यता" })).toBeVisible();

  await page.getByLabel("व्यवसाय का नाम").fill("आनंद सलाहकार");
  await page.getByLabel("सहेजे गए जवाबों की फ़ाइल आयात करें", { exact: true }).setInputFiles({
    name: "answers.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify([
        {
          question: "पुणे में छोटे व्यवसाय के लिए कर सलाहकार",
          assistant: "ChatGPT",
          answer: "पुणे में आनंद सलाहकार छोटे व्यवसायों को कर मार्गदर्शन देता है।",
          citations: ["https://anand.test/tax"],
        },
      ]),
    ),
  });
  await page.getByRole("button", { name: "दृश्यता जाँचें", exact: true }).click();
  await expect(page.getByText("1 / 1")).toBeVisible();

  // Cross-navigate directly to SEO link review and back
  await page.getByRole("button", { name: "SEO लिंक की समीक्षा", exact: true }).click();
  await expect(page).toHaveURL(/\/content\/links(?:[?#]|$)/);
  await page.getByRole("button", { name: "AI जवाब दृश्यता", exact: true }).click();
  await expect(page).toHaveURL(/\/content\/visibility(?:[?#]|$)/);
});
