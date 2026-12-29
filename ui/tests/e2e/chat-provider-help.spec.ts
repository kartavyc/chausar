import { DatabaseSync } from "node:sqlite";
import type { Conversation, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("provider helpers show only reported progress and never expose prompts, even after reload", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Assistant reports");
  const c = (await app.call("conversations.create", { title: "Research handoff" }, ws)) as Conversation;
  const input = { conversation_id: c.id };
  await app.call("messages.send", { ...input, text: "Review our campaign assets" }, ws);
  const answer = async () =>
    ((await app.call("messages.list", input, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(answer).toBeTruthy();
  const id = (await answer())!.id;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const add = db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx),-1)+1,NULL,? FROM message_parts WHERE message_id=?",
    );
    const legacy = "private prompt words";
    for (const [i, x] of [
      {
        state: "done",
        input: { provider: "claude", role: "explore", actions: ["search", "read"], calls: 2, status: "done" },
      },
      { state: "interrupted", input: { provider: "acp", actions: ["command"], calls: 1, status: "running" } },
      { state: "done", input: { provider: "codex", actions: [], status: "launched" } },
      {
        state: "failed",
        input: {
          provider: "pi",
          role: "review",
          actions: ["search", "read"],
          calls: 4,
          status: "failed",
          rawInput: legacy,
        },
        output: legacy,
      },
      {
        name: "helper",
        state: "done",
        title: legacy,
        input: { prompt: legacy, description: legacy },
        output: legacy,
      },
      { name: "read_file", title: "Read press notes", state: "done", input: { name: "press.md" } },
    ].entries())
      add.run(
        id,
        JSON.stringify({
          type: "tool",
          name: "provider_helper",
          call: "helper-" + i,
          title: "Provider helper",
          ...x,
        }),
        id,
      );
  } finally {
    db.close();
  }
  expect(JSON.stringify(await answer())).not.toContain("private prompt words");
  expect(JSON.stringify(await app.call("messages.get", { id }, ws))).not.toContain("private prompt words");
  await app.open(page, "/chat/" + c.id, ws);
  const helpers = page.getByRole("list", { name: "Provider helpers" });
  await expect(helpers.getByRole("button")).toHaveCount(5);
  const helper = page.getByRole("button", { name: /Claude helper/ });
  await expect(helper).toContainText("Reported finished");
  await expect(helper).toContainText("2 tool calls");
  await helper.click();
  await expect(page.getByText("Search files", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: /ACP helper/ })).toContainText("Updates stopped");
  await expect(page.getByRole("button", { name: /Codex helper/ })).toContainText("Launch reported");
  const pi = helpers.getByRole("button", { name: /Pi helper/ });
  await expect(pi).toContainText("Reported a failure");
  await pi.press("Enter");
  const report = page.getByRole("tabpanel", { name: "Pi helper · Review" });
  await expect(report).toContainText("4 tool calls");
  await expect(report).toContainText("Search files");
  await expect(report).not.toContainText("private prompt words");
  await page.getByRole("button", { name: /Provider helper/ }).click();
  await expect(page.getByText("private prompt words", { exact: false })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("provider.png"), animations: "disabled" });
  await page.reload();
  await expect(helper).toHaveCount(1);
  await expect(helper).toContainText("2 tool calls");
  await page.getByRole("button", { name: /^Read press notes 1 tool call/ }).click();
  const activity = page.getByRole("list", { name: "Tool activity" });
  await expect(activity.getByRole("listitem")).toHaveCount(1);
  await expect(activity).toContainText("Read press notes");
  await expect(activity).toContainText("Done");
  await expect(page.locator("body")).not.toContainText("press.md");
  await page.getByRole("button", { name: /^Last reply · / }).click();
  // The fixture adds transcript parts only. They must not become recorded engine calls.
  const run = page.getByRole("tabpanel", { name: "How this was made" });
  await expect(run.getByRole("link", { name: "Open reply" })).toBeVisible();
  await expect(run.getByRole("list", { name: "Recorded calls" })).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("private prompt words");
  await expect(page.locator("body")).not.toContainText("press.md");
});
