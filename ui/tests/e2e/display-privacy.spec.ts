import type { Conversation, File, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { png } from "./pictures";

test("preview choices follow a second window, keep chat navigation and open only the original picture", async ({
  page,
  app,
  context,
}, info) => {
  const ws = await app.workspace("Photo studio");
  const chat = (await app.call("conversations.create", { title: "Listing review" }, ws)) as Conversation;
  const path = "Apartment.png";
  const image = (await app.call("files.write", { path, base64: png(460, 230, 20) }, ws)) as File;
  const input = { conversation_id: chat.id };
  await app.call("messages.send", { ...input, text: "Read this listing", files: [image.id] }, ws);
  await expect
    .poll(async () =>
      ((await app.call("messages.list", input, ws)) as Message[]).some(
        (m) => m.sender.kind === "agent" && m.state === "complete",
      ),
    )
    .toBe(true);
  await app.call("files.write", { path, base64: png(320, 420, 73), expect_version: image.version }, ws);
  await page.setViewportSize({ width: 1280, height: 780 });
  await app.open(page, "/settings/privacy", ws);
  const excerpts = page.getByRole("switch", { name: /Show chat excerpts/ });
  const pictures = page.getByRole("switch", { name: /Show attached pictures/ });
  await expect(excerpts).toBeChecked();
  await expect(pictures).toBeChecked();
  const second = await context.newPage();
  await app.open(second, "/chat/" + chat.id, ws);
  await second.getByRole("button", { name: "Conversations", exact: true }).click();
  const listItem = second.locator("li", {
    has: second.getByRole("link", { name: "Listing review", exact: true }),
  });
  const photo = second.getByRole("img", { name: path });
  await expect(photo).toBeVisible();
  const initial = (await listItem.innerText())
    .split("\n")
    .map((v) => v.trim())
    .filter(Boolean);
  const snippet = initial.find((v) => v.length > 15 && v !== "Listing review");
  expect(snippet).toBeTruthy();
  await excerpts.click();
  await pictures.click();
  await expect(listItem).not.toContainText(snippet!);
  await expect(listItem).toContainText("Listing review");
  await expect(photo).toHaveCount(0);
  const requests: string[] = [];
  second.on("request", (r) => {
    if (r.url().includes(image.id)) requests.push(r.url());
  });
  await second.reload();
  const chip = second
    .getByRole("article")
    .first()
    .getByRole("button", { name: /^Apartment\.png\b/ });
  await expect(chip).toContainText("Version 1");
  expect(requests).toEqual([]);
  await chip.click();
  const opened = second.getByRole("dialog").getByRole("img", { name: path });
  await expect.poll(() => opened.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(460);
  await second.keyboard.press("Escape");
  const home = await context.newPage();
  await app.open(home, "/", ws);
  const recent = home.getByRole("link", { name: /Listing review/ }).first();
  await expect(recent).toBeVisible();
  await expect(recent).not.toContainText(snippet!);
  await page.reload();
  await expect(excerpts).not.toBeChecked();
  await expect(pictures).not.toBeChecked();
  await expect(page.getByRole("button", { name: "Saved meetings" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("privacy.png") });
  await page.getByRole("button", { name: "Reset previews" }).click();
  await expect(photo).toBeVisible();
  const conversations = second.getByRole("button", { name: "Conversations", exact: true });
  if ((await conversations.getAttribute("aria-expanded")) === "false") await conversations.click();
  await expect(listItem).toContainText(snippet!);
  await expect(recent).toContainText(snippet!);
  await page.getByRole("link", { name: "Notice previews", exact: true }).press("Enter");
  await expect(page.getByRole("heading", { name: "Notices" })).toBeInViewport();
});

test("local counts never list contents or include a different account or workspace", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("West studio");
  const other = await app.workspace("East studio");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ colorScheme: "dark" });
  await app.open(page, "/settings/privacy", ws);
  const count = (text: string) => page.getByRole("listitem").filter({ hasText: text });
  await expect(count("Saved meetings")).toContainText("0");
  await page.evaluate(
    async ({ ws, other }) => {
      const store = (workspace: string, area: string, member?: string) => {
        const id = JSON.stringify([location.host, workspace, area, ...(member ? [member] : [])]);
        localStorage.setItem(
          "chausar.chat-draft.v1." + id,
          JSON.stringify({
            text: "Private draft",
            files: [],
            saved: area === "new" ? [{ id: "parked", text: "Other draft", files: [] }] : [],
          }),
        );
      };
      store(ws, "new");
      store(ws, "home");
      store(other, "new");
      store(ws, "extra", "unrelated");
      await new Promise<void>((resolve, reject) => {
        const open = indexedDB.open("chausar.meetings");
        open.onsuccess = () => {
          const db = open.result;
          const tx = db.transaction("meetings", "readwrite");
          for (const [workspace, identity] of [
            [ws, "owner"],
            [other, "owner"],
            [ws, "unrelated"],
          ]) {
            tx.objectStore("meetings").put({
              id: "one",
              scope: JSON.stringify([location.host, workspace, identity]),
              title: "Private meeting",
            });
          }
          tx.oncomplete = () => {
            db.close();
            resolve();
          };
          tx.onabort = () => reject(tx.error);
        };
      });
    },
    { ws, other },
  );
  await page.getByRole("button", { name: "Refresh counts" }).click();
  await expect(count("Saved meetings")).toContainText("1");
  await expect(count("Saved chat drafts")).toContainText("3");
  await expect(page.getByRole("main")).not.toContainText("Private draft");
  await expect(page.getByRole("main")).not.toContainText("Private meeting");
  await page.screenshot({ path: info.outputPath("privacy-phone.png") });
  await page.getByRole("link", { name: "My notes", exact: true }).click();
  await expect(page).toHaveURL(/work\/notes/);
  await page.getByRole("button", { name: "New note" }).click();
  const editor = page.getByRole("dialog", { name: "New note" });
  await editor.getByLabel("Note title").fill("Private note");
  await editor.getByLabel("Note details").fill("Private details");
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(editor).toBeHidden();
  await page.goto(app.url + "/settings/privacy");
  await expect(count("My notes")).toContainText("1");
  await expect(page.getByRole("main")).not.toContainText("Private note");

  const name = "Review phone";
  const { code } = (await app.call("devices.pair_start", { name, role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/settings/privacy");
  for (const title of ["My notes", "Saved chat drafts", "Saved meetings"])
    await expect(count(title)).toContainText("0");
  await page.getByRole("button", { name: "Saved meetings" }).click();
  const recordings = page.getByRole("dialog", { name: "Meeting recordings" });
  await expect(recordings.getByText("No recordings on this device.")).toBeVisible();
  await recordings.getByRole("button", { name: "Close" }).click();
  await page.getByRole("link", { name: "Your access" }).press("Enter");
  await expect(page.getByRole("heading", { name: "Your access" })).toBeInViewport();
  await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
});
