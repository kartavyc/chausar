import AxeBuilder from "@axe-core/playwright";
import { readFile } from "node:fs/promises";
import { DatabaseSync } from "node:sqlite";
import type { Conversation, File, Message } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function seed(app: Stage, earlier = false) {
  const ws = await app.workspace("Weekly review");
  const c = (await app.call("conversations.create", { title: "Interview activity" }, ws)) as Conversation;
  const path = "Sources.csv";
  const original = "Source,Booked\nInbound,16\nReferral,23";
  const file = (await app.call("files.write", { path, text: original }, ws)) as File;
  const input = { conversation_id: c.id };
  await app.call("messages.send", { ...input, text: "Show this week by source", files: [file.id] }, ws);
  const response = async () =>
    ((await app.call("messages.list", input, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(response).toBeTruthy();
  const answer = (await response())!.id;
  const spec = await app.call(
    "view.check",
    {
      spec: {
        type: "stack",
        items: [
          { type: "text", text: "Interviews by source", size: "heading" },
          {
            type: "chart",
            kind: "bar",
            x: "Source",
            series: [{ key: "n", label: "Booked" }],
            data: [
              { Source: "Inbound", n: 16 },
              { Source: "Referral", n: 23 },
            ],
          },
          { type: "text", text: "Open positions", size: "heading" },
          {
            type: "table",
            columns: [{ label: "Region", key: "area" }],
            rows: [{ area: "Pune" }, { area: "Delhi" }],
          },
        ],
      },
    },
    ws,
  );
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const add = db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx),-1)+1,NULL,? FROM message_parts WHERE message_id=?",
    );
    for (const part of [
      { type: "view", spec },
      {
        type: "tool",
        name: "files.changed",
        call: "change",
        title: "Changed files",
        state: "done",
        output: ["Notes/actions.md"],
      },
      { type: "file", file_id: file.id, name: "Archive.csv", size: file.size, mime: file.mime },
    ])
      add.run(answer, JSON.stringify(part), answer);
    if (earlier) {
      const insert = db.prepare(
        "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'owner','complete','Follow up',?,?)",
      );
      for (let n = 0; n < 42; n++) insert.run("msg_follow_" + n, ws, c.id, Date.now(), Date.now());
    }
  } finally {
    db.close();
  }
  await app.call("files.write", { path, text: "Newer,99", expect_version: 1 }, ws);
  return { ws, path: "/chat/" + c.id, original, answer };
}

test("chat results preview only the requested revision and explore a single saved result", async ({
  app,
  page,
}, info) => {
  const { ws, path, original, answer } = await seed(app);
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Files and results" }).click();
  const picker = page.getByRole("dialog", { name: "Files and results" });
  const rows = picker.getByRole("listitem");
  await expect(rows).toHaveCount(5);
  const legacy = rows.filter({ hasText: "Archive.csv" });
  await expect(legacy).toContainText("Version unknown");
  await expect(legacy.getByRole("button", { name: "Preview" })).toHaveCount(0);
  await expect(legacy.getByRole("button", { name: "Open latest in Files" })).toBeVisible();
  await expect(rows.filter({ hasText: "Notes/actions.md" }).getByRole("button")).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("results.png"), animations: "disabled" });
  const checks = await new AxeBuilder({ page }).analyze();
  expect(
    checks.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map((v) => [v.id, v.nodes.map((n) => n.target)]),
  ).toEqual([]);
  const type = picker.getByRole("combobox", { name: "Result type" });
  await type.click();
  await page.getByRole("option", { name: "Files", exact: true }).click();
  await expect(rows).toHaveCount(2);
  await type.click();
  await page.getByRole("option", { name: "All results" }).click();
  await rows.filter({ hasText: "Sources.csv" }).getByRole("button", { name: "Preview" }).click();
  const preview = page.getByRole("dialog", { name: "Sources.csv" });
  await expect(preview).toContainText("Sent version 1");
  await expect(preview).not.toContainText("Newer");
  const download = page.waitForEvent("download");
  await preview.getByRole("button", { name: "Download this version" }).click();
  expect(await readFile(await (await download).path(), "utf8")).toBe(original);
  await page.keyboard.press("Escape");
  await expect(preview).toBeHidden();
  const search = picker.getByPlaceholder("Search names, columns or senders");
  await search.fill("regiON");
  await expect(rows).toHaveCount(1);
  await rows.getByRole("button", { name: "Explore" }).click();
  const table = page.getByRole("dialog", { name: "Open positions" });
  await expect(table).toContainText("Pune");
  await expect(table).not.toContainText("Inbound");
  await page.keyboard.press("Escape");
  await expect(search).toHaveValue("regiON");
  await search.fill("booked");
  await expect(rows).toHaveCount(1);
  await rows.getByRole("button", { name: "Explore" }).click();
  const chart = page.getByRole("dialog", { name: "Interviews by source" });
  await expect(chart).toContainText("Snapshot from this reply");
  await expect(chart).not.toContainText("Delhi");
  await chart.getByRole("button", { name: "Go to message" }).click();
  await expect(picker).toBeHidden();
  await expect(page).toHaveURL(new RegExp(path + "\\?message=" + answer));
  await page.getByRole("button", { name: "Files and results" }).click();
  await rows.filter({ hasText: "Sources.csv" }).getByRole("button", { name: "Preview" }).click();
  await preview.getByRole("button", { name: "Open latest in Files" }).click();
  await expect(picker).toBeHidden();
  await expect(page.getByText("Newer", { exact: true }).first()).toBeVisible();
});

test("phone menu keeps the search while checking earlier messages on request", async ({
  app,
  page,
}, info) => {
  const { ws, path } = await seed(app, true);
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Files and results" }).click();
  const picker = page.getByRole("dialog", { name: "Files and results" });
  const search = picker.getByPlaceholder("Search names, columns or senders");
  await search.fill("interviews");
  await expect(picker).toContainText("No matching results");
  await picker.getByRole("button", { name: "Check earlier messages" }).click();
  await expect(picker.getByRole("listitem")).toHaveCount(1);
  await expect(picker).toContainText("Interviews by source");
  await search.fill("");
  await expect(picker.getByRole("listitem")).toHaveCount(5);
  expect(await picker.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("results-phone.png"), animations: "disabled" });
});
