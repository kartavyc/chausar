import type { Agent, Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

test.use({ trace: "off" });

async function twoChats(app: Stage) {
  const ws = await app.workspace("Sample workshop");
  const agent = (await app.call("agents.create", { name: "Mira", folder: "Dispatch" }, ws)) as Agent;
  const ids: string[] = [];
  for (const title of ["Morning", "Evening"]) {
    const chat = (await app.call(
      "conversations.create",
      { agent_ids: [agent.id], title },
      ws,
    )) as Conversation;
    ids.push(chat.id);
    await app.call("messages.send", { conversation_id: chat.id, text: "Check the " + title + " stock." }, ws);
  }
  const counts = () =>
    Promise.all(
      ids.map(async (id) => ((await app.call("conversations.get", { id }, ws)) as Conversation).unread),
    );
  await expect.poll(counts).toEqual([1, 1]);
  // Three replies across two chats distinguish the folder total from the icon count.
  await app.call("messages.send", { conversation_id: ids[0], text: "Check the labels too." }, ws);
  await expect.poll(counts).toEqual([2, 1]);
  return { ws, ids, counts };
}

test.describe("narrow touch browser", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 800 } });
  test("a folded folder reflects the reader's unread replies across chats", async ({ app, page }) => {
    const { ws, counts } = await twoChats(app);
    await app.open(page, "/files", ws);
    await page
      .getByRole("navigation", { name: "Main" })
      .getByRole("button", { name: "More", exact: true })
      .tap();
    const sheet = page.getByRole("dialog", { name: "Main" });
    const folder = sheet.getByRole("button", { name: /^Dispatch/ });
    await folder.tap();
    await expect(folder).toHaveAccessibleName(/Dispatch.*3 unread/);
    for (const [action, expected] of [
      ["Mark as read", 0],
      ["Mark as unread", 1],
    ] as const) {
      await folder.tap();
      await sheet.getByRole("button", { name: "More for Mira" }).tap();
      await page.getByRole("menuitem", { name: action, exact: true }).tap();
      await expect.poll(async () => (await counts()).reduce((sum, n) => sum + n, 0)).toBe(expected);
      await folder.tap();
      await expect(folder).toHaveAccessibleName(expected === 0 ? "Dispatch" : /Dispatch.*1 unread/);
    }
  });
});

test("the desktop bridge gets one badge count per unread chat and clears after reading", async ({
  app,
  page,
}) => {
  const { ws, ids, counts } = await twoChats(app);
  const snapshots: unknown[] = [];
  await page.exposeFunction("recordBadge", (snapshot: unknown) => snapshots.push(snapshot));
  await page.addInitScript(
    ({ url, token }) => {
      if (location.origin !== url) return;
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          window: { getCurrentWindow: () => ({ label: "main" }) },
          webview: { getCurrentWebview: () => ({ label: "main" }) },
          event: { listen: async () => () => {} },
          core: {
            invoke: async (command: string, args: { snapshot?: unknown }) => {
              if (command === "begin_badge") return 1;
              if (command === "report_badge") {
                await (
                  window as unknown as { recordBadge: (snapshot: unknown) => Promise<number> }
                ).recordBadge(args.snapshot);
                return true;
              }
            },
          },
        },
      });
    },
    { url: app.url, token: app.token },
  );
  await app.open(page, "/files", ws);
  const badge = (unread: number) =>
    expect.poll(() => snapshots.at(-1)).toEqual({ unread, local_owner: true });
  await badge(2);
  for (const [index, id] of ids.entries()) {
    await page.goto(app.url + "/chat/" + id);
    await expect.poll(counts).toEqual(index ? [0, 0] : [0, 1]);
    // Read positions are private. Refocusing asks for a fresh snapshot without a shared event.
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await badge(1 - index);
  }
});
