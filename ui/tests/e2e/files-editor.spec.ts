import type { ReadOut } from "../../src/contracts";
import { test, expect } from "./fixtures";

test("create a file and preserve the right draft when switching files and reloading", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Workshop");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const other = "Notes/stock.txt";
  await app.call("files.write", { path: other, text: "Boxes" }, ws);
  await app.open(page, "/files?path=Notes", ws);
  await button("New text file").click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox", { name: /File name/ }).fill("hours.md");
  await dialog.getByRole("textbox", { name: /Contents/ }).fill("# Monday");
  await button("Create file").click();
  await expect(page.getByRole("heading", { name: "Monday" })).toBeVisible();
  await button("Edit").click();
  const input = page.getByRole("textbox", { name: "Contents of hours.md" });
  await input.fill("# Tuesday");
  await button("Preview").click();
  await expect(page.getByRole("heading", { name: "Tuesday" })).toBeVisible();
  await button("stock.txt").click();
  await expect(input).toHaveCount(0);
  await expect(page.getByText("Boxes", { exact: true })).toBeVisible();
  await button("Edit").click();
  await expect(page.getByRole("textbox", { name: "Contents of stock.txt" })).toHaveValue("Boxes");
  await button("Notes/hours.md").click();
  await expect(input).toHaveValue("# Tuesday");
  await page.reload();
  await expect(input).toHaveValue("# Tuesday");
  await button("Review changes").click();
  await expect(page.getByText("Added: # Tuesday")).toBeVisible();
  await page.screenshot({ path: info.outputPath("review.png") });
  await input.press("Control+s");
  await expect(page.getByRole("region", { name: "Unsaved files" })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Tuesday" })).toBeVisible();
  expect(((await app.call("files.read", { path: other }, ws)) as ReadOut).text).toBe("Boxes");
});

test("another writer cannot be overwritten by an old draft, and a copy stays separate", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Team notes");
  const path = "Plan.txt";
  const source = (await app.call("files.write", { path, text: "Initial plan" }, ws)) as { id: string };
  await app.open(page, "/files?file=" + source.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Edit").click();
  const input = page.getByRole("textbox", { name: "Contents of Plan.txt" });
  await input.fill("My edits");
  await app.call("files.write", { path, text: "Team edits" }, ws);
  await expect(page.getByText("This file changed while you were editing.")).toBeVisible();
  await expect(button("Save")).toHaveCount(0);
  await expect(page.getByText("Removed: Team edits")).toBeVisible();
  await expect(page.getByText("Added: My edits")).toBeVisible();
  await input.press("Control+s");
  await page.screenshot({ path: info.outputPath("conflict.png") });
  await page.locator("aside").getByRole("button", { name: "Save a copy" }).click();
  await button("Save copy").click();
  await expect(page.getByRole("heading", { name: "Plan-2.txt" })).toBeVisible();
  expect(((await app.call("files.read", { path }, ws)) as ReadOut).text).toBe("Team edits");
  expect(((await app.call("files.read", { path: "Plan-2.txt" }, ws)) as ReadOut).text).toBe("My edits");
});

test("a conflicting copy name cannot overwrite an existing file, and the draft survives cancellation", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Copies");
  const file = (await app.call("files.write", { path: "Notes.txt", text: "Original" }, ws)) as { id: string };
  await app.call("files.write", { path: "Notes-2.txt", text: "Taken" }, ws);
  await app.open(page, "/files?file=" + file.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Edit").click();
  const input = page.getByRole("textbox", { name: "Contents of Notes.txt" });
  await input.fill("New draft");
  await button("Save a copy").click();
  const form = page.getByRole("dialog");
  await button("Save copy").click();
  await expect(form.getByText("This name is taken. Choose another file name.")).toBeVisible();
  await form.getByRole("textbox", { name: /File name/ }).fill("Notes.xlsx");
  await expect(button("Save copy")).toBeDisabled();
  await button("Cancel").click();
  await expect(input).toHaveValue("New draft");
  await button("Versions").click();
  await page
    .getByRole("region", { name: "Unsaved files" })
    .getByRole("button", { name: "Notes.txt", exact: true })
    .click();
  await expect(input).toHaveValue("New draft");
  await button("Discard draft").click();
  await button("Discard draft").filter({ visible: true }).last().click();
  await expect(page.getByRole("region", { name: "Unsaved files" })).toHaveCount(0);
  expect(((await app.call("files.read", { path: "Notes-2.txt" }, ws)) as ReadOut).text).toBe("Taken");
  expect(((await app.call("files.read", { path: "Notes.txt" }, ws)) as ReadOut).text).toBe("Original");
});

test("a binary workbook is never offered the plain text editor", async ({ app, page }) => {
  const ws = await app.workspace("Stock counts");
  // Empty ZIP, deliberately no readable worksheet. A binary preview with no rows must stay read only.
  const content = Buffer.alloc(22);
  content.set([0x50, 0x4b, 0x05, 0x06]);
  const file = (await app.call(
    "files.write",
    { path: "orders.xlsx", base64: content.toString("base64") },
    ws,
  )) as { id: string };
  await app.open(page, "/files?file=" + file.id, ws);
  await expect(page.getByRole("heading", { name: "orders.xlsx" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
});
