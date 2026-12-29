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
  await expect(review).toBeDisabled();
  const region = dialog.getByRole("combobox", { name: /Region/ });
  await expect(region).toContainText("South");
  await region.click();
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

test("review titled choices, defaults and empty selections in Hindi before sending wire values", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Lookup choices");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [fixture], env: {} };
  const { id } = (await app.call("mcp.add", { name: "research", transport }, ws)) as { id: string };
  await app.call("mcp.test", { id }, ws);
  await app.call("mcp.classify", { id, tool: "lookup", effect: "fetch" }, ws);
  await app.open(page, "/chat", ws);
  const work = app.call("mcp.research.lookup", { mode: "rich" }, ws) as Promise<{ text: string }>;
  await page.getByRole("button", { name: "research का सवाल देखें" }).click();
  const dialog = page.getByRole("dialog", { name: "टूल का सवाल" });
  const review = dialog.getByRole("button", { name: "जवाब जाँचें" });
  const brief = dialog.getByRole("checkbox", { name: "Brief summary (brief)" });
  const details = dialog.getByRole("checkbox", { name: "Detailed results (details)" });
  const related = dialog.getByRole("checkbox", { name: "Related findings (related)" });
  const note = dialog.getByRole("textbox", { name: /Short note/ });
  await expect(dialog).toContainText("टूल ने कुछ सुझाए गए जवाब पहले से भर दिए हैं।");
  await expect(dialog.getByRole("combobox", { name: /Region/ })).toContainText("Northern region (north)");
  await expect(dialog.getByRole("spinbutton", { name: /Results/ })).toHaveValue("2");
  await expect(dialog.getByRole("spinbutton", { name: /^score/ })).toHaveValue("0");
  await expect(dialog.getByRole("textbox", { name: /^hint/ })).toHaveValue("");
  await expect(note).toHaveValue("sample");
  await expect(brief).toBeChecked();
  await expect(dialog.getByRole("group", { name: /Topics/ })).toHaveAccessibleDescription("1 से 2 विकल्प चुनें");
  await brief.uncheck();
  await expect(review).toBeDisabled();
  await brief.check();
  await details.check();
  await related.check();
  await expect(review).toBeDisabled();
  await related.uncheck();
  await note.fill("x");
  await expect(review).toBeDisabled();
  await note.fill("sample-note-573");
  await dialog.getByRole("button", { name: "खाली चयन इस्तेमाल करें" }).click();
  await review.click();
  await expect(dialog).toContainText("Northern region (north)");
  await expect(dialog).toContainText("Brief summary (brief)");
  await expect(dialog).toContainText("Detailed results (details)");
  await expect(dialog).toContainText("कोई विकल्प नहीं चुना गया");
  expect(await app.call("mcp.forms", {}, ws)).toHaveLength(1);
  await dialog.getByRole("button", { name: "ये जवाब भेजें" }).click();
  expect((await work).text).toBe("accept");
  await expect(dialog).toBeHidden();
});

test("review each question separately for one write on a server with no lookup tools", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Action questions");
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [fixture], env: {} };
  const { id } = (await app.call("mcp.add", { name: "studio", transport }, ws)) as { id: string };
  await app.call("mcp.test", { id }, ws);
  await app.call("mcp.classify", { id, tool: "lookup", effect: "send" }, ws);
  await app.open(page, "/chat", ws);
  const work = app.call("mcp.studio.lookup", { mode: "rounds" }, ws) as Promise<{ text: string }>;
  await page.getByRole("button", { name: "Review question from studio" }).click();
  const dialog = page.getByRole("dialog", { name: "Tool question" });
  await expect(dialog).toContainText("Original request");
  await expect(dialog).toContainText('"rounds"');
  await expect(dialog).toContainText("Declining cannot undo changes");
  const send = dialog.getByRole("button", { name: "Send answers and continue" });
  await expect(send).toHaveCount(0);
  await dialog.getByRole("button", { name: "Review answers" }).click();
  await expect(dialog).toContainText("No answers to send.");
  expect(await app.call("mcp.forms", {}, ws)).toHaveLength(1);
  await send.click();
  await page.getByRole("button", { name: "Review question 2 from studio" }).click();
  await expect(dialog).toContainText("Question 2 for the same request");
  await expect(dialog).toContainText("Name the milestone");
  await expect(dialog).toContainText('"rounds"');
  await expect(send).toHaveCount(0);
  const review = dialog.getByRole("button", { name: "Review answers" });
  await expect(review).toBeDisabled();
  await dialog.getByRole("textbox", { name: /Milestone/ }).fill("milestone-42");
  await review.click();
  await expect(dialog).toContainText("milestone-42");
  expect(JSON.stringify(await app.call("mcp.forms", {}, ws))).not.toContain("milestone-42");
  await send.click();
  expect((await work).text).toBe("accept");
  await expect(dialog).toBeHidden();
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("dismissing a Hindi review closes only that request, including a late question", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Lotus Press");
  const other = await app.workspace("Other shop");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [fixture], env: {} };
  for (const name of ["studio", "research"]) {
    const { id } = (await app.call("mcp.add", { name, transport }, ws)) as { id: string };
    await app.call("mcp.test", { id }, ws);
    await app.call("mcp.classify", { id, tool: "lookup", effect: "fetch" }, ws);
  }
  await app.open(page, "/chat", ws);
  const first = app.call("mcp.studio.lookup", { mode: "dismiss" }, ws) as Promise<{ text: string }>;
  const second = app.call("mcp.research.lookup", { mode: "empty" }, ws) as Promise<{ text: string }>;
  const notice = page.getByRole("button", { name: "studio का सवाल देखें" });
  const next = page.getByRole("button", { name: "research का सवाल देखें" });
  await expect(next).toBeVisible();
  await notice.click();
  const dialog = page.getByRole("dialog", { name: "टूल का सवाल" });
  await expect(dialog).toContainText("Lotus Press");
  await expect(dialog).toContainText("studio");
  await expect(dialog).toContainText("lookup");
  const rows = (await app.call("mcp.forms", {}, ws)) as { id: string; server: string; server_id: string }[];
  const id = rows.find((form) => form.server === "studio")!.id;
  const otherServer = rows.find((form) => form.server === "research")!.server_id;
  const operations = (await app.call("system.operations", {})) as {
    name: string;
    input_schema: { properties?: Record<string, unknown> };
  }[];
  const answer = operations.find((op) => op.name === "mcp.answer_form")!.input_schema.properties;
  await expect(
    app.call("mcp.answer_form", { id, server_id: otherServer, accept: false }, ws),
  ).rejects.toThrow();
  expect(await app.call("mcp.forms", {}, other)).toEqual([]);
  await expect(app.call("mcp.answer_form", { id, accept: false }, other)).rejects.toThrow();
  await dialog.getByRole("textbox", { name: /Short note/ }).fill("never-share-this");
  await page.keyboard.press("Escape");
  expect((await first).text).toBe(answer?.cancel ? "after-cancel-decline" : "after-decline-decline");
  await expect(notice).toHaveCount(0);
  await expect(app.call("mcp.answer_form", { id, accept: false }, ws)).rejects.toThrow();
  await next.click();
  await expect(dialog).toContainText("research");
  await expect(dialog.getByRole("textbox")).toHaveValue("");
  await dialog.getByRole("button", { name: "जवाब जाँचें" }).click();
  await expect(dialog).toContainText("भेजने के लिए कोई जवाब नहीं है।");
  await dialog.getByRole("button", { name: "ये जवाब भेजें" }).click();
  expect((await second).text).toBe("accept");
  expect(await app.call("mcp.forms", {}, ws)).toEqual([]);
});

test("an unsupported redirect or request to run another tool gets only a refusal", async ({ app }) => {
  const ws = await app.workspace("Declined requests");
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [fixture], env: {} };
  const { id } = (await app.call("mcp.add", { name: "research", transport }, ws)) as { id: string };
  await app.call("mcp.test", { id }, ws);
  await app.call("mcp.classify", { id, tool: "lookup", effect: "fetch" }, ws);
  for (const mode of ["url", "extra-call"]) {
    const result = (await app.call("mcp.research.lookup", { mode }, ws)) as { text: string };
    expect(result.text).toBe("rejected");
    expect(await app.call("mcp.forms", {}, ws)).toEqual([]);
  }
});
