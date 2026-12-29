import AxeBuilder from "@axe-core/playwright";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Agent, Conversation } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

async function plans(app: Stage, hindi: boolean) {
  const ws = await app.workspace("Paper Finch");
  const agent = (await app.call("agents.create", { name: "Teal" }, ws)) as Agent;
  const { id } = (await app.call(
    "conversations.create",
    { title: "Travel notes", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  await app.call(
    "briefings.settings_save",
    {
      morning: false,
      morning_at: "08:00",
      evening: false,
      evening_at: "18:00",
      quiet_from: "00:00",
      quiet_to: "00:00",
    },
    ws,
  );
  await app.call("briefings.primary_save", { agent_id: agent.id, expected: 0, daily: 1 }, ws);
  const meeting = "msg_" + id.slice(-30) + "01";
  const arrival = "msg_" + id.slice(-30) + "02";
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN");
    const insert = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'owner','complete',?,?,?)",
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    const now = Date.now();
    for (const [key, text] of [
      [
        meeting,
        hindi ? "कल मेरी मीटिंग पुणे में 14:00 बजे है।" : "I agreed to meet Nila at Blue Hall at 2pm tomorrow.",
      ],
      [arrival, hindi ? "कल मैं पुणे में 14:30 बजे पहुँचूँगी।" : "I'll arrive at Blue Hall tomorrow at 14:30."],
    ] as const) {
      insert.run(key, ws, id, text, now, now);
      part.run(key, JSON.stringify({ type: "text", text }));
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return { ws, id, meeting, arrival };
}

for (const hindi of [false, true]) {
  test(`Review both times without sending, withdraw a corrected arrival (${hindi ? "Hindi phone" : "English"})`, async ({
    page,
    app,
  }, info) => {
    // The app fixture has already connected and tested its loopback provider.
    // Count every request from here, including model discovery, across Home and review.
    const connected = app.ai.seen.length;
    const { ws, id, meeting, arrival } = await plans(app, hindi);
    const seen: string[] = [];
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        seen.push(JSON.parse(raw.toString()).op);
        server.send(raw);
      });
    });
    if (hindi) await page.setViewportSize({ width: 360, height: 740 });
    await page.addInitScript((hi) => {
      if (hi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" }));
      // A test-only clipboard. Do not touch the system clipboard.
      Object.defineProperty(navigator, "clipboard", {
        value: {
          writeText: async (text: string) => {
            document.body.dataset.copied = text;
          },
        },
      });
    }, hindi);
    await app.open(page, "/", ws);
    const list = page.getByRole("region", { name: hindi ? "रोज़ के सुझाव" : "Daily updates" });
    await expect(
      list.getByRole("link", { name: hindi ? /मीटिंग .*2:00/ : /Meeting at 2:00/ }),
    ).toHaveAttribute("href", `/chat/${id}?message=${meeting}`);
    await expect(list.getByRole("link", { name: hindi ? /आगमन .*2:30/ : /Arrival at 2:30/ })).toHaveAttribute(
      "href",
      `/chat/${id}?message=${arrival}`,
    );
    await expect(list).not.toContainText(/Nila|Blue Hall|पुणे/);
    const review = hindi ? "मसौदा देखें" : "Review draft";
    const open = list.getByRole("button", { name: review });
    await open.focus();
    await page.screenshot({ path: info.outputPath("times.png"), animations: "disabled" });
    await open.press("Enter");
    const dialog = page.getByRole("dialog", { name: review });
    const draft = dialog.getByRole("textbox", { name: hindi ? "संदेश" : "Message" });
    await expect(draft).toHaveValue(/2:30.*2:00/);
    await expect(draft).not.toHaveValue(/Nila|Blue Hall|पुणे/);
    await expect(dialog).toContainText("Asia/Kolkata");
    expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    await page.screenshot({ path: info.outputPath("review.png"), animations: "disabled" });
    const scan = await new AxeBuilder({ page })
      .include('[role="dialog"]')
      .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
      .analyze();
    expect(scan.violations.map((v) => v.id)).toEqual([]);
    const copy = dialog.getByRole("button", { name: hindi ? "मसौदा कॉपी करें" : "Copy draft" });
    const edited = (await draft.inputValue()) + (hindi ? " धन्यवाद।" : " Thank you.");
    await draft.fill(edited);
    await copy.click();
    await expect(page.locator("body")).toHaveAttribute("data-copied", edited);
    await draft.press("Escape");
    await expect(dialog).toHaveCount(0);
    await open.click();
    await expect(draft).not.toHaveValue(edited);
    await expect(page.locator("textarea[data-message]")).toHaveValue("");
    await app.call(
      "messages.edit",
      {
        id: arrival,
        text: hindi ? "कल मैं पुणे में 13:50 बजे पहुँचूँगी।" : "I'll arrive at Blue Hall tomorrow at 13:50.",
      },
      ws,
    );
    await expect(dialog).toHaveCount(0);
    await expect(list).toHaveCount(0);
    expect(
      seen.filter((op) =>
        ["agents.ask", "messages.send", "inbox.draft", "inbox.send", "conversations.create"].includes(op),
      ),
    ).toEqual([]);
    expect(app.ai.seen).toHaveLength(connected);
  });
}

test("a missed chat event cannot leave a copyable draft", async ({ app, page }) => {
  const { ws, meeting } = await plans(app, false);
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async () => {
          document.body.dataset.copied = "yes";
        },
      },
    });
  });
  await app.open(page, "/", ws);
  const section = page.getByRole("region", { name: "Daily updates" });
  await section.getByRole("button", { name: "Review draft" }).click();
  const dialog = page.getByRole("dialog", { name: "Review draft" });
  await expect(dialog).toBeVisible();
  // Change the fixture without an event. Copy must read the live evidence
  // even though the update on this screen still looks current.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    const text = "I agreed to meet Nila at Blue Hall at 3pm tomorrow.";
    db.exec("PRAGMA busy_timeout=4000; BEGIN");
    db.prepare("UPDATE messages SET text=?,updated_at=? WHERE id=?").run(text, Date.now(), meeting);
    db.prepare("UPDATE message_parts SET body=? WHERE message_id=? AND idx=0").run(
      JSON.stringify({ type: "text", text }),
      meeting,
    );
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await dialog.getByRole("button", { name: "Copy draft" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(section).toHaveCount(0);
  await expect(page.locator("body")).not.toHaveAttribute("data-copied", "yes");
});
