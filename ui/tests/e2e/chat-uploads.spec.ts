import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const input = (page: Page) => page.getByRole("textbox", { name: /Message Chausar/ });
const tray = (page: Page) => page.getByRole("list", { name: "Attached files" });
const fixture = (name: string) => ({
  name,
  mimeType: "text/plain",
  buffer: Buffer.from("synthetic notes for " + name),
});
async function choose(page: Page, name: string) {
  const picker = page.waitForEvent("filechooser");
  await button(page, "Attach files").click();
  await (await picker).setFiles(fixture(name));
}

test("retry after a lost receipt keeps the numbered file and the exact message draft", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio");
  await app.call("files.write", { path: "Attachments/brief.txt", text: "Earlier work" }, ws);
  await app.open(page, "/chat/new", ws);
  await expect(page.getByRole("button", { name: "Who can read this chat?" })).toContainText(
    "Owner devices only",
  );
  const receipts: string[] = [];
  await page.route("**/files?**", async (route) => {
    const u = new URL(route.request().url());
    if (u.searchParams.get("path") !== "Attachments/brief 2.txt") return route.continue();
    receipts.push(u.searchParams.get("upload_id") ?? "");
    if (receipts.length === 1) {
      const saved = await route.fetch();
      expect(saved.ok()).toBeTruthy();
      return route.abort();
    }
    return route.continue();
  });
  await input(page).fill("Check the launch plan for the next intake.");
  await choose(page, "brief.txt");
  await expect(tray(page)).toContainText("Upload interrupted");
  await input(page).press("Enter");
  await expect(input(page)).toHaveValue("Check the launch plan for the next intake.");
  await page.screenshot({ path: info.outputPath("retry.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("retry-phone.png") });
  await button(page, "Retry upload of brief.txt").click();
  await expect(button(page, "Remove brief 2.txt")).toBeVisible();
  await expect(page.getByText(/Saved attachments stay/)).toBeVisible();
  expect(receipts).toHaveLength(2);
  expect(receipts[0]).toBeTruthy();
  expect(receipts[1]).toBe(receipts[0]);
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(receipts[0]);
  await expect(app.call("files.get", { path: "Attachments/brief 3.txt" }, ws)).rejects.toThrow();
  await button(page, "Send").click();
  await expect(page.getByRole("article", { name: "You said" })).toContainText("brief 2.txt");
});

test("attachment slots include pending drops and pasted images and a cancelled upload releases its slot", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Work samples");
  await app.open(page, "/chat/new", ws);
  await expect(page.getByRole("button", { name: "Who can read this chat?" })).toContainText(
    "Owner devices only",
  );
  let release!: () => void;
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const names: string[] = [];
  await page.route("**/files?**", async (route) => {
    const name = new URL(route.request().url()).searchParams.get("path") ?? "";
    names.push(name);
    await wait;
    return name.endsWith("sample-0.txt") ? route.abort() : route.continue();
  });
  try {
    await input(page).evaluate(async (node) => {
      const canvas = document.createElement("canvas");
      const c = canvas.getContext("2d")!;
      c.fillStyle = "seagreen";
      c.fillRect(0, 0, 300, 150);
      const png = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!)));
      const data = new DataTransfer();
      data.items.add(new File([png], "cover.png", { type: "image/png" }));
      node.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData: data }));
      const many = new DataTransfer();
      for (let n = 0; n < 20; n++)
        many.items.add(new File(["a sample"], "sample-" + n + ".txt", { type: "text/plain" }));
      node.dispatchEvent(new DragEvent("drop", { bubbles: true, dataTransfer: many }));
    });
    await expect(tray(page).getByRole("listitem")).toHaveCount(20);
    await expect(tray(page).getByRole("progressbar", { name: "Uploading sample-0.txt" })).toBeVisible();
    await expect(tray(page).locator('img[src^="blob:"]')).toBeVisible();
    await expect(page.getByText(/^A message can have up to 20 attachments/)).toBeVisible();
    await choose(page, "too-many.txt");
    await expect(tray(page).getByRole("listitem")).toHaveCount(20);
    await expect(button(page, "Remove too-many.txt")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("in-progress.png") });
    const cancelled = page.waitForEvent("requestfailed", {
      predicate: (request) => new URL(request.url()).searchParams.get("path") === "Attachments/sample-0.txt",
      timeout: 3500,
    });
    await button(page, "Remove sample-0.txt").click();
    await cancelled;
    await choose(page, "final.txt");
    await expect(button(page, "Remove final.txt")).toHaveCount(1);
  } finally {
    release();
  }
  await expect(tray(page).getByRole("progressbar")).toHaveCount(0);
  await expect(button(page, "Send")).not.toHaveAttribute("aria-disabled", "true");
  expect(names).not.toContain("Attachments/too-many.txt");
  expect(names).not.toContain("Attachments/sample-19.txt");
  await expect(app.call("files.get", { path: "Attachments/sample-0.txt" }, ws)).rejects.toThrow();
  await expect(app.call("files.get", { path: "Attachments/final.txt" }, ws)).resolves.toMatchObject({
    version: 1,
  });
});

test("retry keeps an unsent attachment on this device if workspace access changed", async ({ page, app }) => {
  const ws = await app.workspace("Private drafts");
  await app.open(page, "/chat/new", ws);
  await expect(page.getByRole("button", { name: "Who can read this chat?" })).toContainText(
    "Owner devices only",
  );
  let requests = 0;
  await page.route("**/files?**", (route) => {
    requests++;
    return route.abort();
  });
  await choose(page, "prices.txt");
  await expect(button(page, "Retry upload of prices.txt")).toBeVisible();
  await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] });
  await button(page, "Retry upload of prices.txt").click();
  await expect(tray(page)).toContainText("On device");
  await expect(button(page, "Save in Files")).toBeVisible();
  expect(requests).toBe(1);
  await expect(app.call("files.get", { path: "Attachments/prices.txt" }, ws)).rejects.toThrow();
});

test("long attachment names and retry details wrap without covering actions in a small composer", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Upload review");
  await page.setViewportSize({ width: 320, height: 710 });
  await app.open(page, "/chat/new", ws);
  await expect(page.getByRole("button", { name: "Who can read this chat?" })).toContainText(
    "Owner devices only",
  );
  await page.route("**/files?**", (route) => route.abort());
  const name = "project" + "revision".repeat(11) + ".txt";
  await input(page).fill("Review only");
  await choose(page, name);
  const item = tray(page).getByRole("listitem");
  const retry = button(page, "Retry upload of " + name);
  const remove = button(page, "Remove " + name);
  await expect(retry).toBeVisible();
  await expect(remove).toBeVisible();
  await expect(item).toContainText("Upload interrupted");
  await expect(item.getByText(name, { exact: true })).toBeVisible();
  expect(
    await item.evaluate((el) =>
      [el, ...el.querySelectorAll("bdi,span")].every((child) => child.scrollWidth <= child.clientWidth + 1),
    ),
  ).toBe(true);
  await expect(button(page, "Send")).toBeDisabled();
  await remove.click();
  await expect(tray(page)).toHaveCount(0);
  await expect(input(page)).toHaveValue("Review only");
  await expect(button(page, "Send")).toBeEnabled();
});
