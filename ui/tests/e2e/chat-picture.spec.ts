import type { Page } from "@playwright/test";
import type {
  AssetList,
  ContentProject,
  Conversation,
  File,
  GenerationProvider,
  Message,
} from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { png } from "./pictures";

async function pictureChat(app: Stage, label: string) {
  const ws = await app.workspace(label);
  const c = (await app.call("conversations.create", { title: "New listing" }, ws)) as Conversation;
  const path = "House.png";
  const sent = (await app.call("files.write", { path, base64: png(460, 230, 20) }, ws)) as File;
  const input = { conversation_id: c.id };
  await app.call("messages.send", { ...input, text: "Review the listing", files: [sent.id] }, ws);
  await expect
    .poll(async () =>
      ((await app.call("messages.list", input, ws)) as Message[]).some(
        (m) => m.sender.kind === "agent" && m.state === "complete",
      ),
    )
    .toBe(true);
  const newer = (await app.call(
    "files.write",
    { path, base64: png(320, 420, 73), expect_version: sent.version },
    ws,
  )) as File;
  const list = async () => (await app.call("content.assets", {}, ws)) as AssetList;
  return { ws, sent, newer, list, path: "/chat/" + c.id };
}
async function review(page: Page) {
  await page.getByRole("button", { name: "Open House.png" }).click();
  await page.getByRole("button", { name: "Edit in Content" }).click();
  const dialog = page.getByRole("dialog", { name: "Edit in Content" });
  await expect(dialog).toContainText("Sent version 1");
  await expect(dialog.getByRole("button", { name: "Copy and open editor" })).toBeEnabled();
  return dialog;
}
test("a reviewed picture opens the actual editor with the sent bytes and keeps the current file intact", async ({
  app,
  page,
}, info) => {
  const { ws, sent, newer, list, path } = await pictureChat(app, "North Studio");
  await app.open(page, path, ws);
  const dialog = await review(page);
  await expect(dialog).toContainText(/Owner devices only in .*North Studio/);
  await expect(dialog).toContainText("including future members");
  await page.screenshot({ path: info.outputPath("review.png"), animations: "disabled" });
  await dialog.getByRole("button", { name: /AI variation/ }).click();
  await expect(dialog.getByText(/Connect an image provider/)).toBeVisible();
  await dialog.getByRole("button", { name: "Back" }).click();
  await expect(page.getByRole("button", { name: "Edit in Content" })).toBeVisible();
  expect((await list()).total).toBe(0);
  await page.getByRole("button", { name: "Edit in Content" }).click();
  await dialog.getByRole("button", { name: "Copy and open editor" }).click();
  await expect(page).toHaveURL(/content\/projects\//);
  const id = new URL(page.url()).pathname.split("/").pop();
  const project = async () => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  const assets = await list();
  expect(assets.total).toBe(1);
  expect(assets.assets[0]).toMatchObject({ sha256: sent.sha256, width: 460, height: 230 });
  expect((await project()).body).toMatchObject({ source: assets.assets[0]?.id });
  const edit = page.getByRole("form", { name: "Add a change" });
  await edit.getByText("Words", { exact: true }).click();
  await edit.getByRole("textbox", { name: "Words" }).fill("Viewings on Saturday");
  await edit.getByRole("button", { name: "Add and save" }).click();
  await expect.poll(async () => (await project()).version).toBe(2);
  expect(await app.call("files.get", { id: sent.id }, ws)).toMatchObject({ sha256: newer.sha256 });
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});
test("a variation starts from the exact attachment and requires a separate quote and decision", async ({
  app,
  page,
}, info) => {
  const { ws, sent, list, path } = await pictureChat(app, "Sunrise Studio");
  const providers = (await app.call("content.providers", {}, ws)) as GenerationProvider[];
  const submissions: unknown[] = [];
  const estimates: unknown[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "content.providers") {
        socket.send(
          JSON.stringify({
            id: req.id,
            ok: providers.map((p) => ({ ...p, connected: p.id === "gemini_images" })),
          }),
        );
        return;
      }
      if (req.op === "content.generate") {
        submissions.push(req.input);
        socket.send(JSON.stringify({ id: req.id, error: { code: "denied", message: "Blocked by test" } }));
        return;
      }
      if (req.op === "content.generate_quote") estimates.push(req.input);
      server.send(raw);
    });
  });
  await page.setViewportSize({ width: 390, height: 790 });
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await app.open(page, path, ws);
  const dialog = await review(page);
  await dialog.getByRole("button", { name: /AI variation/ }).click();
  await expect(dialog.getByRole("combobox", { name: "Made by" })).toContainText("Gemini");
  await expect(dialog.getByText(/including future members/)).toBeInViewport({ ratio: 0.98 });
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("variation.png"), animations: "disabled" });
  await dialog.getByRole("button", { name: "Copy and prepare draft" }).click();
  const draft = page.getByRole("dialog", { name: "Make with AI" });
  await expect(draft).toContainText("House.png");
  const assets = await list();
  expect(assets.assets[0]?.sha256).toEqual(sent.sha256);
  expect(estimates).toEqual([]);
  await draft.getByRole("textbox", { name: "What to make" }).fill("Warm evening light");
  await draft.getByRole("button", { name: "See the price" }).click();
  await expect.poll(() => estimates).toHaveLength(1);
  expect(estimates[0]).toMatchObject({
    provider: "gemini_images",
    refs: [assets.assets[0]?.id],
    prompt: "Warm evening light",
  });
  await draft.getByRole("button", { name: "Cancel" }).click();
  expect(submissions).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});

test("a file withheld after the preview cannot be copied or opened as a project", async ({ app, page }) => {
  const { ws, sent, list, path } = await pictureChat(app, "East Studio");
  await app.open(page, path, ws);
  const dialog = await review(page);
  await app.call("files.mark", { id: sent.id, withheld: "Review required" }, ws);
  await dialog.getByRole("button", { name: "Copy and open editor" }).click();
  await expect(page.getByText(/cannot be copied/)).toBeVisible();
  expect((await list()).total).toBe(0);
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
});
