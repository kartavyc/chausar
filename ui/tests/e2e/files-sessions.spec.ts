import type { Terminal } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("terminal output survives hiding, switching to Work and reopening the workspace", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Print desk");
  await app.open(page, "/files?terminal=open", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Run in background").click();
  const form = page.getByRole("dialog");
  await form.getByRole("textbox", { name: /Name/ }).fill("Print report");
  await form
    .getByRole("textbox", { name: /Command/ })
    .fill("printf 'first-line\\n'; sleep 1; printf 'last-line\\n'; exit 7");
  await button("Run command").click();
  const out = page.getByRole("region", { name: "Output of Print report" });
  await expect(out).toContainText("first-line");
  await button("Hide terminal").click();
  await page.goto(app.url + "/work");
  await expect(page.getByText("Exit code 7").filter({ visible: true })).toBeVisible();
  await page.getByRole("button", { name: /Print report/ }).click();
  await expect(out).toContainText("last-line");
  await page.reload();
  await expect(out).toContainText("last-line");
  expect((await out.textContent())?.match(/first-line/g)).toHaveLength(1);
  await button("Search output").click();
  await form.getByRole("searchbox").fill("LAST");
  await expect(form.locator("pre")).toHaveText("last-line");
  await page.keyboard.press("Escape");
  await button("New terminal").click();
  const sessions = async () => (await app.call("terminals.list", {}, ws)) as Terminal[];
  try {
    await button("Split view").click();
    await expect(out).toContainText("last-line");
    const shell = page.locator(".xterm-helper-textarea").first();
    await expect(shell).toBeEditable();
    await shell.focus();
    await page.keyboard.type("printf 'ok-%d\\n' 23");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("region", { name: /Output of/ }).first()).toContainText("ok-23");
    await page.screenshot({ path: info.outputPath("split.png") });
    await button("Stack terminals").click();
    await button("Show one terminal").click();
    // A stale link never silently attaches to another running shell.
    await page.goto(app.url + "/files?terminal=missing");
    await expect(page.getByText("That session is no longer listed. Choose one below.")).toBeVisible();
    await expect(page.locator(".xterm-helper-textarea")).toHaveCount(0);
    await page.getByRole("combobox", { name: "Session" }).click();
    await page.getByRole("option", { name: /^Terminal/ }).click();
    await expect(page.getByRole("region", { name: /Output of/ })).toContainText("ok-23");
    await button("Close terminal").click();
    await button("Stop").click();
    await expect.poll(sessions).toEqual([]);
  } finally {
    for (const s of await sessions())
      if (s.kind === "shell") await app.call("terminals.close", { id: s.id }, ws).catch(() => {});
  }
});

test("lines of both file versions stay aligned across uneven edits", async ({ page, app }, info) => {
  const ws = await app.workspace("Open hours");
  const path = "Notes/hours.txt";
  const saved = (await app.call(
    "files.write",
    { path, text: "Open Monday\nClosed Sunday\nCall to book" },
    ws,
  )) as { id: string };
  await app.call("files.write", { path, text: "Open Monday\nOpen Sunday\nBy appointment\nCall to book" }, ws);
  await app.open(page, "/files?path=Notes&file=" + saved.id, ws);
  await page.getByRole("button", { name: "Versions" }).click();
  await page.getByRole("button", { name: "Compare with now" }).click();
  await page.getByRole("radio", { name: "Side by side" }).click();
  await expect(page.getByText("Before", { exact: true })).toBeVisible();
  await expect(page.getByText("Added: By appointment")).toBeVisible();
  const kept = page.getByText("Call to book", { exact: true });
  await expect(kept).toHaveCount(2);
  expect((await kept.first().boundingBox())?.y).toEqual((await kept.last().boundingBox())?.y);
  await page.screenshot({ path: info.outputPath("compare.png") });
  await page.getByRole("radio", { name: "Inline" }).click();
  await expect(kept).toHaveCount(1);
});
