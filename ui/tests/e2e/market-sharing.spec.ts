import { expect, test } from "./fixtures";

test("a host can request changes, share an exact release, and withdraw it without removing installed copies", async ({
  page,
  app,
  browser,
}, info) => {
  const ws = await app.workspace("Minutes");
  const target = await app.workspace("Operations");
  await app.call(
    "skills.save",
    {
      name: "client-notes",
      description: "Summarise each meeting.",
      body: "Record one agreed action per meeting.",
    },
    ws,
  );
  await app.open(page, "/market?view=shared", ws);
  const reviewer = await browser.newPage();
  await app.open(reviewer, "/market?view=shared", target);
  const queue = reviewer.getByRole("region", { name: "Review queue" });
  const review = reviewer.getByRole("dialog", { name: "Review version" });
  const reviewButton = (name: string) => review.getByRole("button", { name, exact: true });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const dialog = page.getByRole("dialog");
  async function submit(notes: string) {
    await button("New submission").click();
    await dialog.getByRole("combobox", { name: "Which" }).click();
    await page.getByRole("option", { name: "client-notes" }).click();
    await dialog.getByLabel("Release notes").fill(notes);
    await button("Preview files").click();
    await expect(dialog.getByText(notes, { exact: true })).toBeVisible();
    await button("Submit for review").click();
    await expect(queue.getByText("Minutes", { exact: false })).toBeVisible();
    await queue.getByRole("button", { name: "Review version" }).click();
    await expect(review.getByText("Submitted by Minutes")).toBeVisible();
    await expect(review.getByText("File fingerprint")).toBeVisible();
    await review.getByRole("combobox", { name: "Decision" }).click();
  }
  await submit("First release");
  await reviewer.getByRole("option", { name: /Clarify the instructions/ }).click();
  await expect(reviewButton("Request changes")).toBeDisabled();
  const reason = "Name who is responsible for each meeting action.";
  await review.getByLabel("Reason for changes").fill(reason);
  await reviewButton("Request changes").click();
  await expect(page.getByText(reason)).toBeVisible();
  await expect(reviewer.getByText(reason)).toHaveCount(0);
  await expect(page.getByText(/Edit the original/)).toBeVisible();
  await expect(queue.getByText("No versions are waiting for review.")).toBeVisible();
  await page.setViewportSize({ width: 390, height: 810 });
  await submit("Use after a discovery call");
  await reviewer.getByRole("option", { name: "Approve and share" }).click();
  await expect(reviewButton("Approve and share")).toBeDisabled();
  await review.getByRole("checkbox").click();
  await reviewer.screenshot({ path: info.outputPath("review.png") });
  await reviewButton("Approve and share").click();
  await expect(queue.getByText("No versions are waiting for review.")).toBeVisible();
  await reviewer.close();
  await expect(button("client-notes")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("shared.png") });
  const buyer = await browser.newPage();
  await app.open(buyer, "/market?view=shared", target);
  await expect(buyer.getByText(/Edit the original/)).toHaveCount(0);
  await buyer.getByRole("button", { name: "client-notes" }).click();
  await buyer.getByRole("button", { name: "Install", exact: true }).click();
  await buyer
    .getByRole("dialog", { name: "Install client-notes?" })
    .getByRole("button", { name: "Install", exact: true })
    .click();
  await expect(buyer.getByRole("dialog", { name: "client-notes is installed" })).toBeVisible();
  await buyer.close();
  await button("Withdraw").click();
  await page
    .getByRole("dialog", { name: "Withdraw client-notes 1.0.0?" })
    .getByRole("button", { name: "Withdraw" })
    .click();
  await expect(button("client-notes")).toHaveCount(0);
  const copies = (await app.call("market.installed", { kind: "skill" }, target)) as {
    items: { title: string }[];
  };
  expect(copies.items.some((x) => x.title === "client-notes")).toBe(true);
});

test("Hindi review shows the source and reads submitted files as plain text", async ({ page, app }) => {
  const ws = await app.workspace("Pine workshop");
  const host = await app.workspace("Review room");
  const skill = (await app.call(
    "skills.save",
    {
      name: "workshop-notes",
      description: "Summarise a workshop.",
      body: "Example markup: <mark>Review sample</mark>",
    },
    ws,
  )) as { id: string };
  const draft = { kind: "skill", item: skill.id, version: "1.0.0", changes: "Workshop notes" };
  const preview = (await app.call("market.share_preview", draft, ws)) as { fingerprint: string };
  await app.call("market.submit", { draft, fingerprint: preview.fingerprint }, ws);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/market?view=shared", host);
  const queue = page.getByRole("region", { name: "समीक्षा कतार" });
  await expect(queue.getByText(/Pine workshop/)).toBeVisible();
  await queue.getByRole("button", { name: "संस्करण जाँचें" }).click();
  const review = page.getByRole("dialog", { name: "संस्करण जाँचें" });
  await expect(review.getByText("Pine workshop ने भेजा")).toBeVisible();
  await review.getByRole("combobox", { name: /फ़ाइलें/ }).click();
  await page.getByRole("option", { name: "SKILL.md", exact: true }).click();
  await expect(review.locator("pre")).toContainText("<mark>Review sample</mark>");
  await expect(review.locator("pre mark")).toHaveCount(0);
  await review.getByRole("combobox", { name: "फ़ैसला" }).click();
  await page.getByRole("option", { name: /निर्देश स्पष्ट करें/ }).click();
  const reject = review.getByRole("button", { name: "बदलाव माँगें" });
  await expect(reject).toBeDisabled();
  await review.getByLabel("बदलाव माँगने की वजह").fill("कार्यशाला का एक उदाहरण जोड़ें।");
  await reject.click();
  await expect(queue.getByText("कोई संस्करण समीक्षा की प्रतीक्षा में नहीं है।")).toBeVisible();
  const history = (await app.call("market.submissions", {}, ws)) as {
    items: { feedback: string; state: string }[];
  };
  expect(history.items).toMatchObject([{ feedback: "कार्यशाला का एक उदाहरण जोड़ें।", state: "declined" }]);
});
