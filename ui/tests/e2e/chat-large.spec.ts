import { DatabaseSync } from "node:sqlite";
import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("2,000 message chat keeps the last draft across 12 switches and a reload", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Testing a busy week");
  const make = (title: string) => app.call("conversations.create", { title }, ws) as Promise<Conversation>;
  const long = await make("Long project");
  const short = await make("New project");
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=4000;BEGIN IMMEDIATE");
    const add = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'owner','complete',?,?,?)",
    );
    const start = Date.now() - 2400000;
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,item,body) VALUES(?,0,NULL,?)");
    for (let i = 1; i <= 2000; i++) {
      const id = "msg_" + long.id + "_" + String(i).padStart(5, "0");
      const text = "Project update " + i;
      add.run(id, ws, long.id, text, start + i * 1000, start + i * 1000);
      part.run(id, JSON.stringify({ type: "text", text }));
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await page.route("https://**", (r) => r.abort());
  await page.setViewportSize({ width: 1430, height: 910 });
  await app.open(page, "/chat/" + short.id, ws);
  const editor = page.locator("#main textarea[data-message]");
  await expect(editor).toBeVisible();
  await editor.fill("Keep this short draft.");
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const link = (id: string) => page.locator('#main a[data-chat-link][href="/chat/' + id + '"]').first();
  const pending = "One thought for the longer project";
  // Measure a user-visible change in the transcript, not the chat list preview.
  // Record elapsed time instead of failing slower machines on a fixed performance target.
  const times: number[] = [];
  for (let i = 0; i < 12; i++) {
    await expect(link(long.id)).toBeVisible();
    const ms = await link(long.id).evaluate(
      (el) =>
        new Promise<number>((done, reject) => {
          const root = document.getElementById("main")!;
          const start = performance.now();
          const timeout = setTimeout(() => {
            watch.disconnect();
            reject(new Error("Missing the final update"));
          }, 5500);
          const watch = new MutationObserver(() => {
            if (!root.querySelector('[role="log"]')?.textContent?.includes("Project update 2000")) return;
            watch.disconnect();
            clearTimeout(timeout);
            requestAnimationFrame(() =>
              requestAnimationFrame(() => done(Math.round(performance.now() - start))),
            );
          });
          watch.observe(root, { childList: true, subtree: true, characterData: true });
          if (!(el instanceof HTMLAnchorElement)) throw new Error("Expected a chat link");
          el.click();
        }),
    );
    times.push(ms);
    await expect(page.getByRole("log").getByText("Project update 2000", { exact: true })).toBeVisible();
    await expect(page.getByText("Project update 1", { exact: true })).toHaveCount(0);
    if (i === 0) await editor.fill(pending);
    else await expect(editor).toHaveValue(pending);
    if (i === 11) break;
    await link(short.id).click();
    await expect(page).toHaveURL(new RegExp(short.id + "$"));
    await expect(editor).toHaveValue("Keep this short draft.");
  }
  await page.reload();
  await expect(editor).toHaveValue(pending);
  await expect(page.getByText("Project update 2000", { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("long-chat.png") });
  await info.attach("Chat switch times in ms", {
    body: JSON.stringify(times),
    contentType: "application/json",
  });
});
