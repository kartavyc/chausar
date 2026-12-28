import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { Conversation, File, Message } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { png } from "./pictures";

async function send(app: Stage, ws: string, files: File[]) {
  const { id } = (await app.call("conversations.create", { title: "File review" }, ws)) as Conversation;
  const input = { conversation_id: id };
  await app.call("messages.send", { ...input, text: "Review this draft", files: files.map((f) => f.id) }, ws);
  await expect
    .poll(async () =>
      ((await app.call("messages.list", input, ws)) as Message[]).some(
        (m) => m.sender.kind === "agent" && m.state === "complete",
      ),
    )
    .toBe(true);
  return "/chat/" + id;
}

async function pick(page: Page, name: string) {
  await page
    .getByRole("dialog", { name: "Files and results" })
    .getByRole("listitem")
    .filter({ hasText: name })
    .getByRole("button", { name: "Preview", exact: true })
    .click();
  const preview = page.getByRole("dialog", { name, exact: true });
  await expect(preview).toContainText("Sent version 1");
  return preview;
}

test("file results keep Markdown, HTML and code inert and download the sent name after a rename", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Release notes");
  const html =
    '<h1 onclick="window.bad=true">Order summary</h1><style>@import "https://media.invalid/font";</style><img src="https://media.invalid/img" onerror="window.bad=true"><form><input autofocus></form><script>window.bad=true</script><iframe src="https://media.invalid/frame"></iframe><svg onload="window.bad=true"></svg><a href="javascript:window.bad=true">Details</a>';
  const markdown =
    "# June orders\n\n**Approved**\n\n[open](chausar:file/file_other) [visit](https://media.invalid/link) ![logo](https://media.invalid/logo)\n\n" +
    html +
    "\n\n```html\n<script>window.bad=true</script>\n```";
  const code = 'const message = "<img src=https://media.invalid/hidden>";\nwindow.bad=true;';
  const nested = "> ".repeat(4000) + "Text at the end";
  const name = "June " + "summary".repeat(10) + ".md";
  const files: File[] = [];
  for (const [path, text] of [
    [name, markdown],
    ["Orders.html", html],
    ["Review.ts", code],
    ["Nested.md", nested],
  ] as const)
    files.push((await app.call("files.write", { path, text }, ws)) as File);
  const path = await send(app, ws, files);
  await app.call("files.write", { path: name, text: "Later revision", expect_version: 1 }, ws);
  await app.call("files.move", { from: name, to: "New name.md" }, ws);
  const outside: string[] = [];
  await page.route("https://media.invalid/**", async (r) => {
    outside.push(r.request().url());
    await r.abort();
  });
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Files and results" }).click();
  const md = await pick(page, name);
  await expect(md.getByRole("heading", { name: "June orders" })).toBeVisible();
  await expect(md.locator("strong")).toHaveText("Approved");
  await expect(md.locator("pre")).toContainText("<script>");
  const unsafe =
    "a, img, svg:not(.lucide), style, script, form, input, iframe, object, embed, [onclick], [onload], [onerror]";
  await expect(md.locator(unsafe)).toHaveCount(0);
  await expect(md.getByRole("button", { name: "open", exact: true })).toHaveCount(0);
  await md.getByRole("button", { name: "Show source" }).click();
  expect(await md.locator("pre").textContent()).toBe(markdown);
  await expect(md.locator(unsafe)).toHaveCount(0);
  const downloading = page.waitForEvent("download");
  await md.getByRole("button", { name: "Download this version" }).click();
  const download = await downloading;
  expect(download.suggestedFilename()).toBe(name);
  expect(await readFile(await download.path(), "utf8")).toBe(markdown);
  await page.keyboard.press("Escape");
  const doc = await pick(page, "Orders.html");
  await expect(doc.getByRole("heading", { name: "Order summary" })).toBeVisible();
  await expect(doc.locator(unsafe)).toHaveCount(0);
  await doc.getByRole("button", { name: "Show source" }).click();
  expect(await doc.locator("pre").textContent()).toBe(html);
  await expect(doc.locator(unsafe)).toHaveCount(0);
  await page.keyboard.press("Escape");
  const script = await pick(page, "Review.ts");
  await expect(script.locator("pre")).toContainText("const message");
  expect(await script.locator("pre").textContent()).toBe(code);
  await expect(script.locator(unsafe)).toHaveCount(0);
  await page.keyboard.press("Escape");
  const deep = await pick(page, "Nested.md");
  await expect(deep.locator("pre")).toContainText("Text at the end");
  expect(await deep.locator("pre").textContent()).toBe(nested);
  expect(await page.evaluate(() => "bad" in window)).toBe(false);
  expect(outside).toEqual([]);
});

test("PDF previews keep the reviewed pages and offer inert text and images", async ({ page, app }) => {
  const ws = await app.workspace("Invoice review");
  await page.setContent('<p>Invoice total 354</p><p style="break-before: page">Second page</p>');
  const original = await page.pdf();
  const pdf = (await app.call(
    "files.write",
    { path: "Draft.pdf", base64: original.toString("base64") },
    ws,
  )) as File;
  await page.setContent(`<img src="data:image/png;base64,${png(160, 300, 52)}" alt="">`);
  const scan = (await app.call(
    "files.write",
    { path: "Scan.pdf", base64: (await page.pdf()).toString("base64") },
    ws,
  )) as File;
  const capabilities = (await app.call("files.preview", { id: pdf.id, version: 1 }, ws)) as {
    pdf_layout?: boolean;
  };
  const path = await send(app, ws, [pdf, scan]);
  await app.call(
    "files.write",
    { path: "Draft.pdf", base64: (await page.pdf()).toString("base64"), expect_version: 1 },
    ws,
  );
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Files and results" }).click();
  const preview = await pick(page, "Draft.pdf");
  await expect(preview).toContainText("Invoice total 354");
  if (capabilities.pdf_layout) {
    await preview.getByRole("button", { name: "Page images" }).click();
    const first = preview.getByRole("img", { name: "Page 1 of 2" });
    await expect(first).toHaveAttribute("src", /^data:image\/png;base64,/);
    const before = await first.getAttribute("src");
    await expect(preview.getByRole("button", { name: "Previous page" })).toBeDisabled();
    const next = preview.getByRole("button", { name: "Next page" });
    await next.focus();
    await page.keyboard.press("Enter");
    const second = preview.getByRole("img", { name: "Page 2 of 2" });
    await expect(second).toHaveAttribute("src", /^data:image\/png;base64,/);
    expect(await second.getAttribute("src")).not.toBe(before);
    await expect(next).toBeDisabled();
    await preview.getByRole("button", { name: "PDF text" }).click();
    await expect(preview).toContainText("Invoice total 354");
    await expect(preview.getByRole("img")).toHaveCount(0);
  } else {
    await expect(preview).toContainText("Page images are unavailable on this server.");
  }
  await expect(preview.locator("iframe, object, embed, a")).toHaveCount(0);
  await page.keyboard.press("Escape");
  const imageOnly = await pick(page, "Scan.pdf");
  await expect(imageOnly).toContainText("There’s no text to preview in this PDF.");
  if (capabilities.pdf_layout) {
    await expect(imageOnly.getByRole("img", { name: "Page 1 of 1" })).toHaveAttribute(
      "src",
      /^data:image\/png;base64,/,
    );
  }
});

test("narrow Hindi previews fit the sent image and change the actual video rate", async ({ page, app }) => {
  const ws = await app.workspace("Catalogue");
  const clip = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d")!;
    const stream = canvas.captureStream(15);
    const recorder = new MediaRecorder(stream, { mimeType: "video/webm;codecs=vp8" });
    const chunks: Blob[] = [];
    recorder.ondataavailable = (e) => chunks.push(e.data);
    const done = new Promise<void>((resolve) => (recorder.onstop = () => resolve()));
    recorder.start();
    for (let i = 0; i < 6; i++) {
      ctx.fillRect(i * 10, 0, 10, 30);
      await new Promise((resolve) => setTimeout(resolve, 80));
    }
    recorder.stop();
    await done;
    stream.getTracks().forEach((track) => track.stop());
    return Array.from(new Uint8Array(await new Blob(chunks).arrayBuffer()));
  });
  const name = "Catalogue" + "2026".repeat(14) + ".webm";
  const video = (await app.call(
    "files.write",
    { path: name, base64: Buffer.from(clip).toString("base64") },
    ws,
  )) as File;
  const image = (await app.call("files.write", { path: "Cover.png", base64: png(900, 200, 10) }, ws)) as File;
  const path = await send(app, ws, [image, video]);
  await app.call("files.write", { path: name, text: "unplayable", expect_version: 1 }, ws);
  await app.call("files.write", { path: "Cover.png", base64: png(200, 900, 15), expect_version: 1 }, ws);
  await page.setViewportSize({ width: 340, height: 720 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, path, ws);
  await page
    .getByRole("button", { name: /Cover\.png/ })
    .first()
    .click();
  const picture = page.getByRole("dialog", { name: "Cover.png" });
  await expect(picture.getByRole("img", { name: "Cover.png" })).toHaveJSProperty("naturalWidth", 900);
  await page.keyboard.press("Escape");
  await page
    .getByRole("button", { name: /Catalogue2026/ })
    .first()
    .click();
  const preview = page.getByRole("dialog", { name });
  const player = preview.locator("video");
  await expect(player).toHaveJSProperty("videoWidth", 300);
  const speed = preview.getByRole("combobox", { name: "वीडियो की गति" });
  await speed.selectOption("1.5");
  await expect(player).toHaveJSProperty("playbackRate", 1.5);
  await player.evaluate((el: HTMLVideoElement) => (el.playbackRate = 0.75));
  await expect(speed).toHaveValue("0.75");
  expect(await preview.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test("a preview from another workspace or a different file revision cannot be shown or downloaded", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("File checks");
  const files: File[] = [];
  for (const name of ["Workspace.md", "Revision.md", "Hash.md"])
    files.push((await app.call("files.write", { path: name, text: "Original" }, ws)) as File);
  const path = await send(app, ws, files);
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const request = JSON.parse(raw.toString());
      if (request.op !== "files.preview") return server.send(raw);
      const file = files.find((f) => f.id === request.input.id)!;
      const mismatch =
        file.name === "Workspace.md"
          ? { workspace_id: "ws_other" }
          : file.name === "Revision.md"
            ? { version: 0 }
            : { sha256: "a".repeat(64) };
      socket.send(
        JSON.stringify({
          id: request.id,
          ok: {
            file: { ...file, ...mismatch },
            kind: "markdown",
            text: "Wrong preview",
            url: "https://media.invalid/wrong",
          },
        }),
      );
    });
  });
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Files and results" }).click();
  for (const file of files) {
    const preview = await pick(page, file.name);
    await expect(preview.getByRole("alert")).toContainText("This version is unavailable.");
    await expect(preview).not.toContainText("Wrong preview");
    await expect(preview.getByRole("button", { name: "Download this version" })).toHaveCount(0);
    await page.keyboard.press("Escape");
  }
});
