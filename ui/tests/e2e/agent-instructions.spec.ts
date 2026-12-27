import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";
import type { Agent } from "../../src/contracts";

test("review a local instructions file, edit, save once, and download the saved words", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio");
  const initial = (await app.call(
    "agents.create",
    { name: "Maya", instructions: "Check the date.", tools: ["browser.snapshot"] },
    ws,
  )) as Agent;
  const id = initial.id;
  const read = async () => (await app.call("agents.get", { id }, ws)) as Agent;
  const writes: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", (e) => {
      if (String(e.payload).includes("agents.update")) writes.push(String(e.payload));
    }),
  );
  await app.open(page, "/agents/" + id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const picker = page.waitForEvent("filechooser");
  await button("Read from file").click();
  await (
    await picker
  ).setFiles({
    name: "AGENTS.md",
    mimeType: "text/markdown",
    buffer: Buffer.from("## Quotes\r\nUse the agreed rate."),
  });
  const popup = page.getByRole("dialog");
  const field = popup.getByRole("textbox", { name: "New instructions" });
  await expect(field).toHaveValue("## Quotes\nUse the agreed rate.");
  await expect(popup.getByText("Check the date.")).toBeVisible();
  await expect(popup).toContainText("Studio");
  await expect(popup).toContainText("AGENTS.md");
  const revised = "Check the date. Quote the agreed rate.";
  await field.fill(revised);
  await page.screenshot({ path: info.outputPath("review.png") });
  expect((await read()).instructions).toBe("Check the date.");
  expect(writes).toHaveLength(0);
  await button("Save instructions").click();
  await expect.poll(async () => (await read()).instructions).toBe(revised);
  expect((await read()).tools).toEqual(initial.tools);
  expect(writes).toHaveLength(1);
  await page.reload();
  await expect(page.getByRole("textbox", { name: "How it should work" })).toHaveValue(revised);
  for (const name of ["AGENTS.md", "CLAUDE.md"]) {
    await button("Download instructions").click();
    const waiting = page.waitForEvent("download");
    await page.getByRole("menuitem", { name, exact: true }).click();
    const download = await waiting;
    expect(download.suggestedFilename()).toBe(name);
    expect(await readFile(await download.path(), "utf8")).toBe(revised);
  }
});

test("bad files stay off the server and a competing instruction edit is kept", async ({ page, app }) => {
  const ws = await app.workspace("Planning");
  const { id } = (await app.call("agents.create", { name: "Ravi", instructions: "Original" }, ws)) as Agent;
  const requests: string[] = [];
  page.on("websocket", (ws) => ws.on("framesent", (e) => requests.push(e.payload.toString())));
  await app.open(page, "/agents/" + id, ws);
  const upload = (bytes: Buffer) =>
    page
      .getByLabel("Choose instructions")
      .setInputFiles({ name: "CLAUDE.md", mimeType: "text/markdown", buffer: bytes });
  for (const text of ["one\u0000two", "one\u202etwo", "f".repeat(65537)]) {
    await upload(Buffer.from(text));
    await expect(page.getByRole("alert").filter({ hasText: /plain text|64 KB/ })).toBeVisible();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  }
  await upload(Buffer.from("Unsent instructions to compare"));
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("textbox")).toHaveValue("Unsent instructions to compare");
  await app.call("agents.update", { id, instructions: "Edited in a different window" }, ws);
  await expect(dialog.getByRole("alert")).toContainText("saved instructions changed");
  await expect(dialog.getByRole("button", { name: "Save instructions" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("textbox", { name: "How it should work" })).toHaveValue(
    "Edited in a different window",
  );
  expect(requests.join(" ")).not.toContain("Unsent instructions to compare");
  expect(requests.join(" ")).not.toContain("agents.update");
});
