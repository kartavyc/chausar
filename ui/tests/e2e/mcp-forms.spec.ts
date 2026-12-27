import { fileURLToPath } from "node:url";
import { expect, test } from "./fixtures";

const fixture = fileURLToPath(new URL("../../../crates/connect/tests/fixtures/mcp_form.py", import.meta.url));
test("only explicit owner review sends a live tool question and its answers stay out of chat", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Tool questions");
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [fixture], env: {} };
  const { id } = (await app.call("mcp.add", { name: "research", transport }, ws)) as { id: string };
  await app.call("mcp.test", { id }, ws);
  await app.call("mcp.classify", { id, tool: "lookup", effect: "fetch" }, ws);
  await app.open(page, "/chat", ws);
  const lookup = () => app.call("mcp.research.lookup", {}, ws) as Promise<{ text: string }>;
  const work = lookup();
  const notice = page.getByRole("button", { name: "Review question from research" });
  await notice.click();
  const dialog = page.getByRole("dialog", { name: "Tool question" });
  await expect(dialog).toContainText("Narrow the results <img src=x>");
  await expect(dialog.locator("img")).toHaveCount(0);
  await expect(dialog).toContainText("/usr/bin/python3");
  const review = dialog.getByRole("button", { name: "Review answers" });
  await expect(review).toBeDisabled();
  await dialog.getByRole("combobox", { name: /Include archived/ }).click();
  await page.getByRole("option", { name: "No", exact: true }).click();
  const count = dialog.getByRole("spinbutton", { name: /Results/ });
  await count.fill("2");
  await expect(review).toBeDisabled();
  await dialog.getByRole("combobox", { name: /Region/ }).click();
  await page.getByRole("option", { name: "North" }).click();
  await count.fill("8");
  await expect(review).toBeDisabled();
  await count.fill("2");
  const note = dialog.getByRole("textbox", { name: /Short note/ });
  await note.fill("sample-note-573");
  await note.press("Enter");
  await review.click();
  await expect(dialog).toContainText("sample-note-573");
  await expect(dialog).toContainText("North");
  await expect(dialog).toContainText("No");
  const waiting = await app.call("mcp.forms", {}, ws);
  expect(waiting).toHaveLength(1);
  expect(JSON.stringify(waiting)).not.toContain("sample-note-573");
  await page.screenshot({ path: info.outputPath("question.png") });
  await dialog.getByRole("button", { name: "Send these answers" }).click();
  expect((await work).text).toBe("accept");
  await expect(notice).toHaveCount(0);
  const again = lookup();
  await notice.click();
  await expect(note).toHaveValue("");
  await dialog.getByRole("button", { name: "Decline question" }).click();
  expect((await again).text).toBe("decline");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});
