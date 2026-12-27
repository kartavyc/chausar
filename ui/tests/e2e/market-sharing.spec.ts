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
    await button("Review version").click();
    await dialog.getByRole("combobox", { name: "Decision" }).click();
  }
  await submit("First release");
  await page.getByRole("option", { name: /Clarify the instructions/ }).click();
  await button("Request changes").click();
  await expect(page.getByText(/Edit the original/)).toBeVisible();
  await page.setViewportSize({ width: 390, height: 810 });
  await submit("Use after a discovery call");
  await page.getByRole("option", { name: "Approve and share" }).click();
  await expect(button("Approve and share")).toBeDisabled();
  await dialog.getByRole("checkbox").click();
  await page.screenshot({ path: info.outputPath("review.png") });
  await button("Approve and share").click();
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
