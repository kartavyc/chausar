import { expect, test } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

test("a reviewed sender rule files only future mail and can be stopped without touching older invoices", async ({
  app,
  page,
}) => {
  test.setTimeout(85_000);
  const workspace = await app.workspace("Paper orders");
  const desk = await organizationMailbox("orders@example.invalid");
  try {
    const connection = await desk.connect(app, workspace);
    const initial = desk.receive("November invoice");
    const { thread } = await filedEmail(app, workspace, connection, "November invoice");
    await app.open(page, "/inbox?t=" + thread.id, workspace);
    const rules = page.getByRole("button", { name: "Email filing rules", exact: true }).first();
    await rules.click();
    const dialog = page.getByRole("dialog");
    const sender = "orders@sender.example.invalid";
    await dialog.getByRole("textbox", { name: "Sender or domain" }).fill(sender);
    await dialog.getByRole("combobox", { name: "Destination folder" }).click();
    await page.getByRole("option", { name: "Projects / Work É", exact: true }).click();
    await dialog.getByRole("button", { name: "Review filing rule" }).click();
    await expect(dialog).toContainText(sender);
    await expect(dialog).toContainText(desk.address);
    await expect(dialog).toContainText(desk.destination);
    expect(desk.filed.size).toBe(0);
    await dialog.getByRole("button", { name: "Save rule" }).click();
    await expect(dialog.getByText("Filing rule saved.")).toBeVisible();
    await dialog.getByText("Close", { exact: true }).click();
    const december = desk.receive("December invoice");
    await expect.poll(() => desk.inbox.has(december.uid), { timeout: 20_000 }).toBe(false);
    expect(desk.inbox.has(initial.uid)).toBe(true);
    expect(desk.filed.size).toBe(1);
    await page.reload();
    await rules.click();
    await dialog.getByRole("button", { name: "Stop", exact: true }).click();
    await expect(dialog).toContainText(sender);
    await dialog.getByRole("button", { name: "Stop filing rule" }).click();
    await expect(dialog.getByText("Filing rule stopped.")).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0);
    const january = desk.receive("January invoice");
    await filedEmail(app, workspace, connection, "January invoice");
    expect(desk.inbox.has(initial.uid)).toBe(true);
    expect(desk.inbox.has(january.uid)).toBe(true);
    expect(desk.commands.filter((c) => c.startsWith("UID MOVE "))).toHaveLength(1);
  } finally {
    await desk.stop();
  }
});
