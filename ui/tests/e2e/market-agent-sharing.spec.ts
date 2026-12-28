import { expect, test } from "./fixtures";

test("an agent release is reviewed, returned for changes, shared and withdrawn", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Draft studio");
  const host = await app.workspace("Review studio");
  const agent = (await app.call(
    "agents.create",
    { name: "Brief editor", instructions: "Check each brief for a clear next step." },
    ws,
  )) as { id: string };
  const chat = (await app.call(
    "conversations.create",
    { title: "Private draft", agent_ids: [agent.id] },
    ws,
  )) as {
    id: string;
  };
  await app.call("messages.send", { conversation_id: chat.id, text: "Private fictional chat marker." }, ws);
  const draft = { kind: "agent", item: agent.id, version: "1.0.0", changes: "First edition" };
  const preview = (await app.call("market.share_preview", draft, ws)) as {
    fingerprint: string;
    files: Record<string, string>;
  };
  expect(preview.files["instructions.md"]).toBe("Check each brief for a clear next step.");
  expect(JSON.stringify(preview.files)).not.toContain("Private fictional chat marker.");
  expect(JSON.stringify(preview.files)).not.toContain("Private draft");

  await app.open(page, "/market?view=shared", ws);
  const reviewer = await browser.newPage();
  await app.open(reviewer, "/market?view=shared", host);
  const queue = reviewer.getByRole("region", { name: "Review queue" });
  const review = reviewer.getByRole("dialog", { name: "Review version" });
  async function submit() {
    await page.getByRole("button", { name: "New submission" }).click();
    const dialog = page.getByRole("dialog", { name: "New submission" });
    await dialog.getByRole("combobox", { name: "Kind" }).click();
    await page.getByRole("option", { name: "Agent", exact: true }).click();
    await dialog.getByRole("combobox", { name: "Which" }).click();
    await page.getByRole("option", { name: "Brief editor", exact: true }).click();
    await dialog.getByLabel("Release notes").fill("First edition");
    await dialog.getByRole("button", { name: "Preview files" }).click();
    const files = page.getByRole("dialog", { name: "Check what will be shared" });
    await files.getByRole("combobox", { name: /Files/ }).click();
    await page.getByRole("option", { name: "instructions.md", exact: true }).click();
    await expect(files.locator("pre")).toHaveText("Check each brief for a clear next step.");
    await files.getByRole("button", { name: "Submit for review" }).click();
    await queue.getByRole("button", { name: "Review version" }).click();
    await review.getByRole("combobox", { name: "Decision" }).click();
  }
  await submit();
  await reviewer.getByRole("option", { name: /Clarify the instructions/ }).click();
  await review.getByLabel("Reason for changes").fill("Explain the expected next step.");
  await review.getByRole("button", { name: "Request changes" }).click();
  await expect(page.getByText("Explain the expected next step.")).toBeVisible();
  await submit();
  await reviewer.getByRole("option", { name: "Approve and share" }).click();
  await review.getByRole("checkbox").check();
  await review.getByRole("button", { name: "Approve and share" }).click();
  await expect(queue.getByText("No versions are waiting for review.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Brief editor", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Withdraw", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Withdraw Brief editor 1.0.0?" })
    .getByRole("button", { name: "Withdraw" })
    .click();
  await expect(page.getByRole("button", { name: "Brief editor", exact: true })).toHaveCount(0);
  await reviewer.close();
});
