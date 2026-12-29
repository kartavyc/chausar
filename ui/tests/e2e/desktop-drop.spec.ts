import { writeFileSync } from "node:fs";
import type { Locator, Page } from "@playwright/test";
import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

type Drop = {
  send: (payload: unknown, old: boolean) => number;
  reads: string[];
  finish: () => void;
};

async function bridge(page: Page) {
  await page.addInitScript(() => {
    type Listener = (event: { payload: unknown }) => void;
    const here = new Set<Listener>(),
      old = new Set<Listener>();
    const listen = (expected: string, list: Set<Listener>) => async (name: string, fn: Listener) => {
      if (name === expected) list.add(fn);
      return () => list.delete(fn);
    };
    const mock: Drop = {
      reads: [],
      finish: () => {},
      send(payload, legacy) {
        const list = legacy ? old : here;
        list.forEach((fn) => fn({ payload }));
        return list.size;
      },
    };
    Object.assign(window, {
      dropped: mock,
      __TAURI__: {
        window: { getCurrentWindow: () => ({ listen: listen("files-dropped-at", here) }) },
        event: { listen: listen("files-dropped", old) },
        core: {
          invoke: async (name: string, args: { path: string }) => {
            if (name !== "take_chat_drop") throw Error("unknown");
            mock.reads.push(args.path);
            if (args.path === "/test/slow.txt")
              await new Promise<void>((resolve) => {
                mock.finish = resolve;
              });
            return new TextEncoder().encode("Synthetic attachment").buffer;
          },
        },
      },
    });
  });
}

async function point(target: Locator) {
  return target.evaluate((node) => {
    const rect = node.getBoundingClientRect();
    return { x: (rect.left + rect.width / 2) / innerWidth, y: (rect.top + rect.height / 2) / innerHeight };
  });
}

async function drop(page: Page, paths: string[], at?: { x: number; y: number }) {
  expect(
    await page.evaluate(
      ({ paths, at }) =>
        (window as unknown as { dropped: Drop }).dropped.send(at ? { ...at, paths } : paths, !at),
      { paths, at },
    ),
  ).toBe(1);
}

test.use({ deviceScaleFactor: 2, viewport: { width: 1360, height: 800 } });

test("window drops choose one chat even if completion order changes or a pane is hidden", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Creative team");
  await app.call("devices.pair_start", { name: "Observer", role: "member", workspaces: [ws] });
  const first = (await app.call("conversations.create", { title: "Editorial" }, ws)) as Conversation;
  const second = (await app.call("conversations.create", { title: "Design" }, ws)) as Conversation;
  await bridge(page);
  await app.open(page, "/chat/" + first.id + "?panel=conversation:" + second.id, ws);
  const main = page.getByRole("main").locator("[data-drop-zone]");
  const side = page.getByRole("complementary", { name: "Details" }).locator("[data-drop-zone]");
  const text = (pane: Locator) => pane.getByRole("textbox", { name: /Message Chausar/ });
  await text(main).fill("Review the story");
  await text(side).fill("Review the cover");
  await page.evaluate(() => {
    document.body.style.zoom = "90%";
  });
  const left = await point(text(main)),
    right = await point(text(side));
  await drop(page, ["/test/slow.txt", "/test/fast.txt"], right);
  await expect(side.getByText("fast.txt")).toBeVisible();
  await drop(page, ["/test/story.txt"], left);
  await expect(main.getByText("story.txt")).toBeVisible();
  await page.evaluate(() => (window as unknown as { dropped: Drop }).dropped.finish());
  await expect(side.getByText("slow.txt")).toBeVisible();
  await expect(side.getByText(/^(slow|fast)\.txt$/)).toHaveText(["slow.txt", "fast.txt"]);
  await expect(main.getByRole("button", { name: /Remove .*\.txt/ })).toHaveCount(1);
  await drop(page, ["/test/no-point.txt"]);
  await expect(
    page.getByText("File not added. Open one chat or folder and try again.", { exact: true }),
  ).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("split-drops.png") });
  await drop(page, ["/test/chrome.txt"], { x: 0, y: 0 });
  await drop(page, ["/test/outside.txt"], { x: -1, y: 0.5 });
  await side.evaluate((el) => {
    el.style.visibility = "hidden";
  });
  await expect(side).toBeHidden();
  await drop(page, ["/test/hidden.txt"], right);
  await side.evaluate((el) => {
    el.style.visibility = "";
  });
  await page.evaluate(() => document.body.appendChild(document.createElement("dialog")).showModal());
  await drop(page, ["/test/modal.txt"], left);
  await page.locator("dialog").evaluate((el) => el.remove());
  expect(await page.evaluate(() => (window as unknown as { dropped: Drop }).dropped.reads)).toEqual([
    "/test/slow.txt",
    "/test/fast.txt",
    "/test/story.txt",
  ]);
  await expect(text(main)).toHaveValue("Review the story");
  await expect(text(side)).toHaveValue("Review the cover");
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain("/test/");
});

test("Files accepts a drop only on the open folder, never Trash or a side chat", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio files");
  await app.call("files.mkdir", { path: "Inbox" }, ws);
  const chat = (await app.call("conversations.create", { title: "Editorial" }, ws)) as Conversation;
  const make = (name: string) => {
    const path = info.outputPath(name);
    writeFileSync(path, name);
    return path;
  };
  await bridge(page);
  await app.open(page, "/files?path=Inbox&panel=conversation:" + chat.id, ws);
  const pane = page.getByRole("complementary", { name: "Details" });
  await expect(pane.getByRole("textbox", { name: /Message Chausar/ })).toBeVisible();
  const folder = page.getByRole("main").locator("[data-drop-zone]");
  await expect(folder).toBeVisible();
  const at = await point(folder);
  await drop(page, [make("invoice.txt")], at);
  await expect(folder.getByText("invoice.txt")).toBeVisible();
  await expect(pane.getByText("invoice.txt")).toHaveCount(0);
  const get = (path: string) => app.call("files.get", { path }, ws);
  await expect(get("Inbox/invoice.txt")).resolves.toMatchObject({ name: "invoice.txt" });
  await expect(get("Attachments/invoice.txt")).rejects.toThrow();
  await page.goto(app.url + "/files?view=trash");
  await expect(page.getByRole("heading", { name: "Files", level: 1 })).toBeVisible();
  await expect(page.locator("[data-drop-zone]")).toHaveCount(0);
  await drop(page, [make("deleted.txt")], at);
  await drop(page, [make("ambiguous.txt")]);
  await expect(
    page.getByText("File not added. Open one chat or folder and try again.", { exact: true }),
  ).toBeVisible();
  await expect(get("Uploads/deleted.txt")).rejects.toThrow();
  await expect(get("Uploads/ambiguous.txt")).rejects.toThrow();
});
