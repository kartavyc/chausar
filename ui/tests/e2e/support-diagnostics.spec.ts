import { readFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, Health, Message, UsageRow } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { expect, test } from "./fixtures";

function trackOps(page: Page) {
  const ops: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      try {
        const frame = JSON.parse(String(payload)) as { op?: string };
        if (frame.op) ops.push(frame.op);
      } catch {
        // Ignore non-JSON frames.
      }
    }),
  );
  return ops;
}

test("owner reviews diagnostics, daily usage, and a redacted agent draft without sending", async ({
  app,
  page,
}) => {
  const wsName = "Synthetic Tea Ledger";
  const otherName = "Unrelated Craft Studio";
  const ws = await app.workspace(wsName);
  const other = await app.workspace(otherName);
  const agent = (await app.call("agents.create", { name: "Kiran" }, ws)) as Agent;
  await app.call("agents.create", { name: "Outside Helper" }, other);

  const privateTitle = "Priya Rao order 4401";
  const privateNote = "Synthetic customer Priya Rao phone 555-0199 address 14 River Lane order 4401";
  const privateReply = "Recorded synthetic note for 4401.";
  const chat = (await app.call("conversations.create", { title: privateTitle }, ws)) as Conversation;
  app.ai.turns.push({ when: privateNote, steps: [() => ({ text: privateReply })] });
  await app.call("messages.send", { conversation_id: chat.id, text: privateNote }, ws);

  const messages = () => app.call("messages.list", { conversation_id: chat.id }, ws) as Promise<Message[]>;
  await expect
    .poll(async () =>
      (await messages()).some(
        (m) => m.state === "complete" && JSON.stringify(m.parts).includes(privateReply),
      ),
    )
    .toBe(true);
  await expect
    .poll(
      () =>
        app.call(
          "usage.summary",
          { from: Date.now() - 86_400_000, to: Date.now() + 86_400_000, by: "day", workspace_id: ws },
          ws,
        ) as Promise<UsageRow[]>,
    )
    .toMatchObject([{ turns: 1, tokens_in: 20, tokens_out: 10 }]);

  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare(
      "INSERT INTO usage_records(run_id,turn,workspace_id,agent_id,provider_id,model,tokens_in,tokens_cached,tokens_out,cost_micros,at) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
    ).run(`other_${other}`, 1, other, null, "openai", "Other model", 9000, 0, 500, null, Date.now());
  } finally {
    db.close();
  }

  app.ai.asked = [];
  const ops = trackOps(page);
  await app.open(page, "/settings/privacy", ws);

  const section = page.getByRole("region", { name: "Diagnostics", exact: true });
  await expect(section.getByRole("button", { name: "Review diagnostics", exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: "Export diagnostics", exact: true })).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Review with an agent", exact: true })).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Daily AI usage", exact: true })).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expect(section.getByRole("table", { name: "Daily AI usage" })).toHaveCount(0);
  expect(ops).not.toContain("system.health");
  expect(ops).not.toContain("usage.summary");

  await section.getByRole("button", { name: "Daily AI usage", exact: true }).click();
  const table = section.getByRole("table", { name: "Daily AI usage" });
  await expect(table).toBeVisible();
  await expect(section).toContainText("Last 7 days in this workspace");
  const usageRows = table.locator("tbody tr");
  await expect(usageRows).toHaveCount(1);
  await expect(usageRows.first().locator("th")).toContainText("In progress");
  await expect(usageRows.first().locator("td")).toHaveText(["1", "30"]);

  await section.getByRole("button", { name: "Review diagnostics", exact: true }).click();
  await expect(section.getByRole("button", { name: "Export diagnostics", exact: true })).toBeVisible();
  const health = (await app.call("system.health", {})) as Health;
  const rawVersion = health.version.split("+", 1)[0];
  const version = rawVersion && /^\d{1,5}\.\d{1,5}\.\d{1,5}$/.test(rawVersion) ? rawVersion : null;
  const versionText = version ?? "Unavailable";
  const failedJobs = (health.jobs.failed ?? 0) > 0;
  const failedText = failedJobs ? "Yes" : "No";

  await expect(section.locator("dt")).toHaveText(["Version", "Database check", "Any failed jobs?"]);
  await expect(section.locator("dd")).toHaveText([versionText, "Passed", failedText]);

  const downloadPromise = page.waitForEvent("download");
  await section.getByRole("button", { name: "Export diagnostics", exact: true }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe("chausar-diagnostics-1.json");
  const exported = JSON.parse(readFileSync((await download.path())!, "utf8"));
  expect(exported).toEqual({
    format: "chausar-diagnostics-1",
    version,
    database_ok: true,
    failed_jobs: failedJobs,
  });

  const sectionText = (await section.textContent()) ?? "";
  const privateValues = [wsName, otherName, privateTitle, "Priya Rao", "555-0199", "14 River Lane", "4401"];
  for (const value of [...privateValues, "9,500", "9500"]) expect(sectionText).not.toContain(value);

  await section.getByRole("button", { name: "Review with an agent", exact: true }).click();
  const reviewDraft = section.getByRole("button", { name: "Review chat draft", exact: true });
  await expect(reviewDraft).toBeDisabled();
  await section.getByRole("combobox", { name: "Choose an agent", exact: true }).click();
  await expect(page.getByRole("option", { name: "Outside Helper", exact: true })).toHaveCount(0);
  await page.getByRole("option", { name: "Kiran", exact: true }).click();
  await expect(reviewDraft).toBeEnabled();
  await reviewDraft.click();

  await expect(page).toHaveURL(app.url + "/chat/new?with=" + encodeURIComponent(agent.id));
  const main = page.getByRole("main");
  await expect(main.getByRole("heading", { name: "What should Kiran work on?", exact: true })).toBeVisible();
  const expectedReport = [
    "Please help me understand these Chausar diagnostics.",
    `Version · ${versionText}`,
    "Database check · Passed",
    `Any failed jobs? · ${failedText}`,
  ].join("\n");
  const composer = main.locator("textarea[data-message]").first();
  await expect(main.getByText("Review this question", { exact: true })).toBeVisible();
  await expect(main).toContainText(`Version · ${versionText}`);
  await expect(main).toContainText("Database check · Passed");
  await expect(main).toContainText(`Any failed jobs? · ${failedText}`);
  await expect(composer).toHaveValue("");

  await main.getByRole("button", { name: "Add to your draft", exact: true }).click();
  await expect(main.getByRole("button", { name: "Add to your draft", exact: true })).toHaveCount(0);
  await expect(composer).toHaveValue(expectedReport);

  const draftText = await composer.inputValue();
  for (const value of privateValues) {
    expect(draftText).not.toContain(value);
    expect(JSON.stringify(exported)).not.toContain(value);
  }
  expect(ops).not.toContain("messages.send");
  expect(ops).not.toContain("conversations.create");
  expect(ops).not.toContain("system.logs");
  expect(app.ai.asked).toEqual([]);
  const conversations = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(conversations.map((c) => c.id)).toEqual([chat.id]);
  expect(await messages()).toHaveLength(2);
});

test("a paired viewer cannot open owner diagnostics or daily AI usage", async ({ app, page }) => {
  const ws = await app.workspace("Shared Tea Counter");
  const ops = trackOps(page);
  await viewer(app, page, [ws], "Read-only observer");
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/settings/privacy");
  await expect(page.getByText("Saved chat drafts", { exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "Diagnostics", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Review diagnostics", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Daily AI usage", exact: true })).toHaveCount(0);
  expect(ops).not.toContain("system.health");
  expect(ops).not.toContain("usage.summary");
});
