import { mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import type {
  Agent,
  ChannelFolderReview,
  ChannelFolders,
  ChannelSettings,
  Conversation,
  Me,
  Pairing,
} from "../../src/contracts";
import { expect, test as base, type Stage } from "./fixtures";
import { caller } from "./seed";

const read = "conversations.channel_folders";
const prepare = "conversations.review_channel_folders";
const write = "conversations.set_channel_folders";
const button = (page: Page | Locator, name: string) => page.getByRole("button", { name, exact: true });
const editor = (page: Page) => page.getByRole("dialog", { name: "Channel folders", exact: true });
const review = (page: Page) => page.getByRole("dialog", { name: "Review folder access", exact: true });

const test = base.extend<{ folders: string[] }>({
  // oxlint-disable-next-line no-empty-pattern
  folders: async ({}, give) => {
    const root = mkdtempSync(join(realpathSync(tmpdir()), "chausar-channel-fixture-"));
    try {
      const folders = Array.from({ length: 8 }, (_, index) => join(root, `Paper designs ${index + 1}`));
      for (const folder of folders) {
        mkdirSync(folder);
        writeFileSync(join(folder, "sample.txt"), "Fictional print studio reference.");
      }
      await give(folders);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  },
});

async function savedFolders(page: Page) {
  // The nested review hides the editor from accessibility queries before the write completes.
  await expect(review(page)).toHaveCount(0);
  await expect(editor(page)).toHaveCount(0);
}

async function studio(app: Stage) {
  const ws = await app.workspace("Print studio");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const { id } = (await app.call(
    "conversations.create",
    {
      title: "Workshop planning",
      kind: "group",
      agent_ids: [lead.id],
    },
    ws,
  )) as Conversation;
  const get = () => app.call(read, { id }, ws) as Promise<ChannelFolders>;
  const select = async (paths: string[]) => {
    const { revision } = await get();
    const proposal = (await app.call(prepare, { id, revision, paths }, ws)) as ChannelFolderReview;
    return { id, revision, paths: proposal.folders.map(({ path }) => path), review: proposal.review };
  };
  const set = async (paths: string[]) => app.call(write, await select(paths), ws) as Promise<ChannelFolders>;
  return { ws, id, lead, get, select, set };
}

async function addPath(dialog: Locator, path: string) {
  await dialog.getByRole("textbox", { name: "Full folder path", exact: true }).fill(path);
  await button(dialog, "Add folder").click();
}

test("the owner cancels a draft, then reviews and saves from a discussion without changing the shortcut", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, lead, get } = await studio(app);
  const [first, second] = folders as [string, string];
  await app.call("files.mkdir", { path: "Workshop files" }, ws);
  const settings = (await app.call("conversations.channel", { id }, ws)) as ChannelSettings;
  await app.call("conversations.set_channel", { ...settings, folder: "Workshop files" }, ws);
  const child = (await app.call(
    "conversations.discuss",
    { channel_id: id, title: "Assembly" },
    ws,
  )) as Conversation;
  const before = await get();

  await app.open(page, "/chat/" + child.id, ws);
  await expect(button(page, "Open folder Workshop files")).toBeVisible();
  await button(page, "Channel folders").click();
  await addPath(editor(page), first);
  await button(editor(page), "Review folder access").click();
  await expect(review(page)).toContainText(first);
  await expect(review(page)).toContainText(lead.name);
  await expect(review(page)).toContainText("non-hidden text files");
  await expect(review(page)).toContainText("The active model provider may keep a copy of file text.");
  await expect(review(page)).toContainText("Shared replies may contain file text");
  await expect(button(review(page), "Keep editing")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(review(page)).toHaveCount(0);
  await expect(button(editor(page), "Review folder access")).toBeFocused();
  await button(editor(page), "Cancel").click();
  await expect(button(page, "Channel folders")).toBeFocused();
  expect(await get()).toEqual(before);

  await button(page, "Channel folders").click();
  const noncanonical = `${first}/.`;
  await addPath(editor(page), noncanonical);
  await addPath(editor(page), second);
  await button(editor(page), "Review folder access").click();
  const reviewedFolderList = review(page).getByRole("list", { name: "Folders these agents can read" });
  const reviewedFolders = reviewedFolderList.getByRole("listitem");
  await expect(reviewedFolders).toHaveCount(2);
  await expect(reviewedFolders.nth(0).getByText(basename(first), { exact: true })).toBeVisible();
  await expect(reviewedFolders.nth(0)).toContainText(first);
  await expect(reviewedFolders.nth(1)).toContainText(second);
  await expect(reviewedFolderList).not.toContainText(noncanonical);
  await button(review(page), "Save folder access").click();
  await savedFolders(page);
  expect((await get()).folders.map(({ path }) => path)).toEqual([first, second]);
  expect(await app.call("conversations.channel", { id }, ws)).toMatchObject({ folder: "Workshop files" });
  expect(await app.call("files.linked", {}, ws)).toEqual([]);
  await page.goto(app.url + "/chat/" + id);
  await button(page, "Channel folders").click();
  await expect(editor(page).getByRole("listitem")).toHaveCount(2);
});

test("editing or closing during a review drops late results and repeated clicks send one call", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get } = await studio(app);
  const [first, second, third] = folders as [string, string, string];
  const delayed = new Map<number, () => void>();
  const reviewIds: number[] = [];
  const cancellations: number[] = [];
  let saves = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op?: string; cancel?: number };
      if (frame.op === prepare) reviewIds.push(frame.id);
      if (frame.op === write) ++saves;
      if (frame.cancel !== undefined) cancellations.push(frame.cancel);
      host.send(message);
    });
    host.onMessage((message) => {
      const { id } = JSON.parse(String(message)) as { id?: number };
      if (id !== undefined && reviewIds.slice(0, 2).includes(id)) {
        if (!delayed.has(id)) delayed.set(id, () => socket.send(message));
      } else {
        socket.send(message);
      }
    });
  });

  await app.open(page, "/chat/" + id, ws);
  await button(page, "Channel folders").click();
  await addPath(editor(page), first);
  const start = button(editor(page), "Review folder access");
  await expect(start).toBeEnabled();
  await start.evaluate((node: HTMLButtonElement) => {
    node.click();
    node.click();
  });
  await expect.poll(() => delayed.size).toBe(1);

  await button(editor(page), `Remove folder ${first}`).click();
  await expect.poll(() => cancellations).toContain(reviewIds[0]);
  await addPath(editor(page), second);
  await start.click();
  await expect.poll(() => delayed.size).toBe(2);
  await page.keyboard.press("Escape");
  await expect(editor(page)).toHaveCount(0);
  await expect(button(page, "Channel folders")).toBeFocused();
  await expect.poll(() => cancellations).toContain(reviewIds[1]);

  await button(page, "Channel folders").click();
  await addPath(editor(page), third);
  await start.click();
  await expect(review(page)).toContainText(third);
  for (const release of delayed.values()) release();
  await expect(review(page)).not.toContainText(first);
  await expect(review(page)).not.toContainText(second);
  await expect(review(page)).toContainText(third);
  expect(reviewIds).toHaveLength(3);
  expect((await get()).folders).toEqual([]);

  const save = button(review(page), "Save folder access");
  await expect(save).toBeEnabled();
  await save.evaluate((node: HTMLButtonElement) => {
    node.click();
    node.click();
  });
  await savedFolders(page);
  expect(saves).toBe(1);
  expect((await get()).folders.map(({ path }) => path)).toEqual([third]);
});

test("a replaced directory requires a fresh review before the owner can save access", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get } = await studio(app);
  const path = folders[0]!;
  const before = await get();
  await app.open(page, "/chat/" + id, ws);
  await button(page, "Channel folders").click();
  await addPath(editor(page), path);
  const start = button(editor(page), "Review folder access");
  const save = button(review(page), "Save folder access");
  await start.click();
  await expect(review(page)).toContainText(path);

  renameSync(path, `${path} moved`);
  mkdirSync(path);
  await save.click();
  await expect(review(page)).toHaveCount(0);
  await expect(editor(page).getByRole("alert")).toBeVisible();
  await expect(editor(page)).toContainText(path);
  expect(await get()).toEqual(before);

  await start.click();
  await expect(review(page)).toContainText(path);
  await save.click();
  await savedFolders(page);
  expect((await get()).folders.map((folder) => folder.path)).toEqual([path]);
});

test("a roster change dismisses the review and reloads the revoked folders and new agents", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, lead, get, set } = await studio(app);
  const [first, second] = folders as [string, string];
  const teammate = (await app.call(
    "agents.create",
    { name: "Asha Rao", role: "Review layouts" },
    ws,
  )) as Agent;
  await set([first]);
  const reads = new Set<number>();
  const delayedReads: (() => void)[] = [];
  let delayReads = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op?: string };
      if (frame.op === read) reads.add(frame.id);
      host.send(message);
    });
    host.onMessage((message) => {
      const { id } = JSON.parse(String(message)) as { id?: number };
      if (id !== undefined && reads.delete(id) && delayReads) {
        delayedReads.push(() => socket.send(message));
      } else {
        socket.send(message);
      }
    });
  });

  await app.open(page, "/chat/" + id, ws);
  await button(page, "Channel folders").click();
  await addPath(editor(page), second);
  await button(editor(page), "Review folder access").click();
  await expect(button(review(page), "Save folder access")).toBeEnabled();
  delayReads = true;
  await app.call(
    "conversations.update",
    { id, expected_agents: [lead.id], agent_ids: [lead.id, teammate.id] },
    ws,
  );
  await expect.poll(() => delayedReads.length).toBeGreaterThan(0);
  await expect(review(page)).toHaveCount(0);
  await expect(editor(page).getByRole("alert")).toContainText("The folders or team changed");
  await expect(button(editor(page), "Review folder access")).toBeDisabled();
  await expect(editor(page)).toContainText(first);
  await expect(editor(page)).toContainText(second);
  expect((await get()).folders).toEqual([]);

  const readsAfterFirstChange = delayedReads.length;
  await app.call(
    "conversations.update",
    { id, expected_agents: [lead.id, teammate.id], agent_ids: [teammate.id, lead.id] },
    ws,
  );
  await expect.poll(() => delayedReads.length).toBeGreaterThan(readsAfterFirstChange);

  delayReads = false;
  for (const release of delayedReads) release();
  await button(editor(page), "Reload folders").click();
  await expect(editor(page)).toContainText("No channel folders selected.");
  await addPath(editor(page), second);
  await button(editor(page), "Review folder access").click();
  await expect(review(page)).toContainText(teammate.name);
  const currentAgents = review(page).getByRole("list", { name: "Current channel agents" });
  await expect(currentAgents.getByRole("listitem")).toHaveText([
    `${teammate.name} (agent)`,
    `${lead.name} (agent)`,
  ]);
  await button(review(page), "Save folder access").click();
  await savedFolders(page);
  expect((await get()).folders.map(({ path }) => path)).toEqual([second]);
});

test("opening review reads the current revision and keeps a stale draft until the owner reloads", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get, set } = await studio(app);
  const [draft, elsewhere] = folders as [string, string];
  await app.open(page, "/chat/" + id, ws);
  await button(page, "Channel folders").click();
  await addPath(editor(page), draft);
  await set([elsewhere]);
  await button(editor(page), "Review folder access").evaluate((node: HTMLButtonElement) => node.click());
  await expect(editor(page).getByRole("alert")).toContainText("The folders or team changed");
  await expect(editor(page)).toContainText("Reloading discards your unsaved folder changes.");
  await expect(editor(page)).toContainText(draft);
  await expect(review(page)).toHaveCount(0);
  await button(editor(page), "Reload folders").click();
  await expect(editor(page)).toContainText(elsewhere);
  await expect(editor(page)).not.toContainText(draft);
  await expect(button(editor(page), "Review folder access")).toBeDisabled();
  expect((await get()).folders.map(({ path }) => path)).toEqual([elsewhere]);
});

test("an unavailable path stays visible and can be removed without access to its files", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get, set } = await studio(app);
  const [first, second, third] = folders as [string, string, string];
  await set([first, second]);
  rmSync(first, { recursive: true });

  await app.open(page, "/chat/" + id, ws);
  await button(page, "Channel folders").click();
  await expect(editor(page).getByRole("listitem").filter({ hasText: first })).toContainText("Unavailable");
  await addPath(editor(page), third);
  await expect(editor(page)).toContainText("Remove unavailable folders before reviewing.");
  await expect(button(editor(page), "Review folder access")).toBeDisabled();
  await button(editor(page), `Remove folder ${first}`).click();
  await button(editor(page), "Review folder access").click();
  await expect(review(page)).toContainText("Folders agents will stop reading");
  await expect(review(page)).toContainText(first);
  await expect(review(page)).toContainText("including after folder access ends");
  await button(review(page), "Save folder access").click();
  await savedFolders(page);
  expect((await get()).folders.map(({ path }) => path)).toEqual([second, third]);
});

test("a paired owner cannot see or change folder paths even on the host address", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get, select, set } = await studio(app);
  const saved = await set([folders[0]!]);
  const removal = await select([]);
  const { code } = (await app.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Workshop tablet" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string; device_id: string } };
  const call = caller(app.url, ok.token);
  const who = (await call("people.me", {}, ws)) as Me;
  expect(who).toMatchObject({ role: "owner" });
  expect(who.host_owner).not.toBe(true);
  await page.addInitScript(
    ([host, workspace]) => {
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/chat/" + id);
  await expect(button(page, "Discussions")).toBeVisible();
  await expect(button(page, "Channel folders")).toHaveCount(0);
  await expect(call(read, { id }, ws)).rejects.toThrow();
  await expect(call(prepare, { id, revision: saved.revision, paths: [] }, ws)).rejects.toThrow();
  await expect(call(write, removal, ws)).rejects.toThrow();
  expect(await get()).toEqual(saved);
});

test("archiving closes folder management and restoring leaves the grants revoked", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get, set } = await studio(app);
  await set([folders[0]!]);
  await app.open(page, "/chat/" + id, ws);
  await button(page, "Channel folders").click();
  await expect(editor(page).getByRole("listitem")).toHaveCount(1);
  await app.call("conversations.archive", { id }, ws);
  await expect(editor(page)).toHaveCount(0);
  await expect(button(page, "Channel folders")).toHaveCount(0);
  await app.call("conversations.restore", { id }, ws);
  await page.goto(app.url + "/chat/" + id);
  await button(page, "Channel folders").click();
  await expect(editor(page)).toContainText("No channel folders selected.");
  expect((await get()).folders).toEqual([]);
});

test("the Hindi review fits on a narrow screen and the editor stops at eight folders", async ({
  app,
  page,
  folders,
}) => {
  const { ws, id, get } = await studio(app);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 360, height: 740 });
  await app.open(page, "/chat/" + id, ws);
  await button(page, "चैनल के फ़ोल्डर").click();
  const dialog = page.getByRole("dialog", { name: "चैनल के फ़ोल्डर", exact: true });
  for (const path of folders) {
    await dialog.getByRole("textbox", { name: "फ़ोल्डर का पूरा पाथ", exact: true }).fill(path);
    await button(dialog, "फ़ोल्डर जोड़ें").click();
  }
  await expect(dialog.getByRole("listitem")).toHaveCount(8);
  await expect(button(dialog, "फ़ोल्डर जोड़ें")).toHaveCount(0);
  await button(dialog, "फ़ोल्डर की पहुँच की समीक्षा करें").click();
  const confirm = page.getByRole("dialog", { name: "फ़ोल्डर की पहुँच की समीक्षा करें", exact: true });
  await expect(confirm).toContainText("चैनल में अभी मौजूद एजेंट");
  await expect(confirm).toContainText("मॉडल का प्रदाता फ़ाइल के टेक्स्ट की एक कॉपी रख सकता है।");
  await expect(confirm).toContainText("साझा किए गए जवाबों में फ़ाइल का टेक्स्ट रह सकता है");
  expect(await confirm.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  expect((await get()).folders).toEqual([]);
});
