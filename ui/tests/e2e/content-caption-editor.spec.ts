import { execFileSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { engineBinary } from "./engine";
import { test, expect } from "./fixtures";
import type { ContentProject, Render, FrameImage } from "../../src/contracts";

const local = fileURLToPath(new URL("../../../tools-local/ffmpeg/bin/ffmpeg", import.meta.url));
const bundled = join(dirname(engineBinary()), process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg");
const ffmpeg = process.env.CHAUSAR_FFMPEG ?? [bundled, local].find(existsSync) ?? "ffmpeg";
import { picture } from "./pictures";
import type { Timeline } from "../../src/features/content/video-time";

const original =
  "1\n00:00:00,000 --> 00:00:00,800\nOpen house\n\n2\n00:00:00,800 --> 00:00:01,800\nFriday at noon\n";

test("correct an existing caption by keyboard, set timing and check actual subtitles, preview and exported pixels", async ({
  page,
  app,
}, info) => {
  test.setTimeout(100000);
  const ws = await app.workspace("Reels");
  const image = await picture(app.call, ws, "house.png", 40);
  const { id } = (await app.call(
    "content.video_create",
    { title: "New listing", asset_ids: [image], seconds_per_picture: 2, crossfade_ms: 0 },
    ws,
  )) as ContentProject;
  const base = (await app.call(
    "content.captions_import",
    { project_id: id, text: original, burn_in: false, language: "en" },
    ws,
  )) as ContentProject;
  const current = async () => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  const frame = async (version: number) =>
    (await app.call("content.frame", { project_id: id, version, at_ms: 1400 }, ws)) as FrameImage;
  await app.open(page, "/content/projects/" + id, ws);
  const captions = page.getByRole("region", { name: "Captions", exact: true });
  const editor = page.getByRole("dialog", { name: "Edit captions" });
  await captions.getByRole("button", { name: /Friday at noon/ }).press("Enter");
  const text = editor.getByRole("textbox", { name: "Caption text" });
  await expect(text).toBeFocused();
  await expect(text).toHaveValue("Friday at noon");
  await text.press("Alt+ArrowUp");
  await expect(text).toHaveValue("Open house");
  await text.press("Alt+ArrowDown");
  await expect(text).toHaveValue("Friday at noon");
  await text.press("End");
  await text.press("ControlOrMeta+a");
  await page.keyboard.type("Sunday at noon");
  await expect(text).toHaveValue("Sunday at noon");
  await text.press("Control+Enter");
  await expect(editor).toBeHidden();
  await expect(captions.getByText("Sunday at noon")).toBeVisible();
  await captions.getByRole("button", { name: /Sunday at noon/ }).click();
  const start = editor.getByLabel("Start in seconds");
  await start.fill("0.4");
  await expect(editor.getByText(/overlaps/)).toBeVisible();
  const save = editor.getByRole("button", { name: "Save captions" });
  await expect(save).toBeDisabled();
  await start.fill("1");
  await editor.getByRole("radio", { name: "On video" }).click();
  const pick = async (label: string, value: string) => {
    await editor.getByRole("combobox", { name: label }).click();
    await page.getByRole("option", { name: value, exact: true }).click();
  };
  await pick("Caption look", "Dark box");
  await pick("Position", "Top");
  await editor.getByRole("slider", { name: "Caption size" }).press("ArrowRight");
  await editor.getByRole("button", { name: "Line 2 of 2" }).click();
  const live = editor.getByRole("img", { name: /Draft caption at/ });
  await expect(live).toBeVisible({ timeout: 15000 });
  const draft = await live.getAttribute("src");
  await page.setViewportSize({ width: 1440, height: 960 });
  // A viewport change can resolve before Chromium recalculates the preview's vh clamp.
  const previewHeight = async () => (await live.boundingBox())?.height;
  await expect.poll(previewHeight).toBeGreaterThan(300);
  await page.screenshot({ path: info.outputPath("caption-editor.png") });
  await page.setViewportSize({ width: 1280, height: 720 });
  await expect.poll(previewHeight).toBeLessThan(300);
  await expect(live).toBeVisible();
  await page.screenshot({ path: info.outputPath("compact.png") });
  await save.click();
  await expect(editor).toBeHidden();
  const project = await current();
  expect(project.version).toBe(base.version + 2);
  expect(project.body).toMatchObject({
    tracks: (base.body as Timeline).tracks,
    captions: {
      language: "en",
      style: { look: "boxed", position: "top", size: 55 },
      burn_in: true,
      cues: [
        { start_ms: 0, end_ms: 800, text: "Open house" },
        { start_ms: 1000, end_ms: 1800, text: "Sunday at noon" },
      ],
    },
  });
  const committed = (await app.call(
    "content.frame",
    { project_id: id, version: project.version, at_ms: 1000 },
    ws,
  )) as FrameImage;
  expect(draft === "data:image/png;base64," + committed.png_base64).toBe(true);
  const proof = await frame(project.version);
  const preview = page.getByRole("region", { name: "Draft preview" });
  await expect(preview.getByRole("img", { name: /The video at/ })).toHaveAttribute(
    "src",
    "data:image/png;base64," + proof.png_base64,
    { timeout: 15000 },
  );
  for (const kind of ["SRT", "VTT"]) {
    await captions.getByRole("button", { name: new RegExp(kind) }).click();
    const value = captions.getByLabel("The captions file");
    await expect(value).toHaveValue(
      kind === "SRT" ? /00:00:01,000 --> 00:00:01,800/ : /00:00:01\.000 --> 00:00:01\.800/,
    );
    await expect(value).toHaveValue(/Sunday at noon/);
  }
  let job = (await app.call("content.render", { project_id: id, format: "mp4" }, ws)) as Render;
  await expect
    .poll(
      async () => {
        job = (await app.call("content.render_get", { id: job.id }, ws)) as Render;
        return ["done", "failed"].includes(job.state);
      },
      { timeout: 60000 },
    )
    .toBe(true);
  expect(job.state, job.error ?? "render failed").toBe("done");
  const link = (await app.call(
    "content.asset_link",
    { id: job.asset_id!, minutes: 1, download: true },
    ws,
  )) as { url: string };
  expect(link.url).toMatch(/^\/files\//);
  const result = await fetch(app.url + link.url, { redirect: "error" });
  expect(result.ok).toBe(true);
  const video = info.outputPath("captioned.mp4");
  writeFileSync(video, Buffer.from(await result.arrayBuffer()));
  const pixels = (file: string, at?: string) =>
    execFileSync(ffmpeg, [
      "-nostdin",
      "-loglevel",
      "error",
      ...(at ? ["-ss", at] : []),
      "-i",
      file,
      "-frames:v",
      "1",
      "-vf",
      "crop=iw:ih/4:0:0,scale=216:96,format=gray",
      "-f",
      "rawvideo",
      "pipe:1",
    ]);
  const png = (key: string, picture: FrameImage) => {
    const file = info.outputPath(key + ".png");
    writeFileSync(file, Buffer.from(picture.png_base64, "base64"));
    return pixels(file);
  };
  const actual = pixels(video, "1.4");
  const previewPixels = png("preview", proof);
  const plainPixels = png("before", await frame(base.version));
  const distance = (a: Buffer, b: Buffer) => a.reduce((n, v, i) => n + Math.abs(v - b[i]!), 0) / a.length;
  const difference = distance(previewPixels, plainPixels);
  expect(difference).toBeGreaterThan(1);
  expect(distance(previewPixels, actual)).toBeLessThan(difference / 2);
});

test("write from scratch, split at the playhead and keep unsaved words when a teammate changes the project", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Short videos");
  const image = await picture(app.call, ws, "view.png", 30);
  const { id } = (await app.call(
    "content.video_create",
    { title: "Lake walk", asset_ids: [image], seconds_per_picture: 2 },
    ws,
  )) as ContentProject;
  const get = async () => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  await app.open(page, "/content/projects/" + id, ws);
  const draft = page.getByRole("region", { name: "Draft preview" });
  await draft.getByRole("button", { name: "Write captions" }).click();
  const editor = page.getByRole("dialog", { name: "Edit captions" });
  const text = editor.getByRole("textbox", { name: "Caption text" });
  await text.fill("Visit at noon");
  const scrub = editor.getByRole("slider", { name: "Moment" });
  await scrub.press("Home");
  await scrub.press("PageUp");
  const at = Number(await scrub.inputValue());
  expect(at).toBeGreaterThanOrEqual(100);
  await editor.getByRole("button", { name: "Split here" }).click();
  const save = editor.getByRole("button", { name: "Save captions" });
  await expect(save).toBeDisabled();
  await text.fill("Book a tour");
  await scrub.press("ArrowRight");
  await editor.getByRole("button", { name: "Start here" }).click();
  await editor.getByRole("radio", { name: "Separate SRT" }).click();
  await save.click();
  await expect(editor).toBeHidden();
  const version = await get();
  expect((version.body as Timeline).captions).toMatchObject({
    burn_in: false,
    cues: [
      { start_ms: 0, end_ms: at, text: "Visit at noon" },
      { start_ms: at + 10, end_ms: 2000, text: "Book a tour" },
    ],
  });
  await expect(draft.getByText(/Separate captions.*Book a tour/)).toBeVisible();
  await draft.getByRole("button", { name: "Edit captions" }).click();
  await editor.getByRole("button", { name: "Remove line" }).click();
  await expect(text).toHaveValue("Visit at noon");
  await text.fill("Waiting for approval");
  await app.call(
    "content.timeline_edit",
    { project_id: id, version: version.version, edits: [{ edit: "trim", clip_id: "c1", duration_ms: 1200 }] },
    ws,
  );
  await expect(editor.getByText(/This draft changed/)).toBeVisible();
  await expect(save).toBeDisabled();
  await expect(text).toHaveValue("Waiting for approval");
  await expect(editor.getByLabel("Unsaved captions to copy")).toHaveValue(
    /00:00:00.000 --> .*\nWaiting for approval/,
  );
  await page.screenshot({ path: info.outputPath("conflict.png") });
  await page.keyboard.press("Escape");
  await editor.getByRole("button", { name: "Keep editing" }).click();
  await expect(text).toHaveValue("Waiting for approval");
  await page.keyboard.press("Escape");
  await editor.getByRole("button", { name: "Discard changes" }).click();
  await expect(editor).toBeHidden();
  expect((await get()).version).toBe(version.version + 1);
  expect(((await get()).body as Timeline).captions).toEqual((version.body as Timeline).captions);
});

test("edit and save a Hindi caption on a compact screen", async ({ app, page }, info) => {
  const ws = await app.workspace("गैलरी");
  const image = await picture(app.call, ws, "tour.png", 55);
  const { id } = (await app.call(
    "content.video_create",
    { title: "Office tour", asset_ids: [image], seconds_per_picture: 2 },
    ws,
  )) as ContentProject;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/content/projects/" + id, ws);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  await page.getByRole("region", { name: "ड्राफ़्ट की झलक" }).getByRole("button", { name: "कैप्शन लिखें" }).click();
  const editor = page.getByRole("dialog", { name: "कैप्शन बदलें" });
  const text = editor.getByRole("textbox", { name: "कैप्शन के शब्द" });
  await text.fill("दोपहर में आइए");
  await expect(editor.getByRole("img")).toBeVisible({ timeout: 15000 });
  expect(await editor.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
  await page.screenshot({ path: info.outputPath("phone.png") });
  await editor.getByRole("button", { name: "कैप्शन सहेजें" }).click();
  await expect(editor).toBeHidden();
  const project = (await app.call("content.project_get", { id }, ws)) as ContentProject;
  expect((project.body as Timeline).captions?.cues[0]?.text).toBe("दोपहर में आइए");
});

test("recover a corrected burn-in after reload and export an earlier cut with its own subtitle file", async ({
  page,
  app,
}) => {
  test.setTimeout(100_000);
  const ws = await app.workspace("Local studio");
  const image = await picture(app.call, ws, "subject.png", 53);
  const { id } = (await app.call(
    "content.video_create",
    { title: "Studio", asset_ids: [image], seconds_per_picture: 2 },
    ws,
  )) as ContentProject;
  const current = async () => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  await app.open(page, "/content/projects/" + id, ws);
  const add = page.getByRole("form", { name: "Add captions" });
  await add
    .locator("input[type=file]")
    .setInputFiles({ name: "timing.srt", mimeType: "application/x-subrip", buffer: Buffer.from(original) });
  await expect(add.getByLabel("Captions as SRT or VTT")).toHaveValue(original);
  expect((await current()).version).toBe(1);
  await add.getByRole("checkbox").uncheck();
  await add.getByRole("button", { name: "Add the captions" }).click();
  const caps = page.getByRole("region", { name: "Captions", exact: true });
  await caps.getByRole("button", { name: /Open house/ }).click();
  const editor = page.getByRole("dialog", { name: "Edit captions" });
  await editor.getByRole("radio", { name: "On video" }).click();
  await editor.getByRole("button", { name: "Save captions" }).click();
  await expect(editor).toBeHidden();
  await expect(caps.getByText("They are drawn into the picture.")).toBeVisible();
  await caps.getByRole("button", { name: /Open house/ }).click();
  const text = editor.getByRole("textbox", { name: "Caption text" });
  await text.fill("आपका स्वागत है");
  await page.reload();
  await caps.getByRole("button", { name: /Open house/ }).click();
  await expect(text).toHaveValue("आपका स्वागत है");
  await expect(editor.getByText(/Recovered caption edits/)).toBeVisible();
  const preview = editor.getByRole("img", { name: /Draft caption at/ });
  await expect(preview).toBeVisible({ timeout: 15000 });
  const png = await preview.getAttribute("src");
  await editor.getByRole("button", { name: "Save captions" }).click();
  await expect(editor).toBeHidden();
  const latest = await current();
  const frame = (await app.call(
    "content.frame",
    { project_id: id, version: latest.version, at_ms: 0 },
    ws,
  )) as FrameImage;
  expect(png === "data:image/png;base64," + frame.png_base64).toBe(true);
  await page.getByRole("button", { name: "Preview version 2", exact: true }).click();
  const review = page.getByRole("dialog", { name: "Version 2" });
  await expect(review.getByText("1080 × 1920 px")).toBeVisible({ timeout: 15000 });
  await expect(review.getByText(/Separate SRT.*Open house/)).toBeVisible();
  await review.getByRole("button", { name: "Export version 2" }).click();
  await expect(review.getByText("The SRT file matches the saved words and times.")).toBeVisible({
    timeout: 60000,
  });
  await expect(review.getByRole("button", { name: "Download SRT" })).toBeVisible();
  await review.getByRole("contentinfo").getByRole("button", { name: "Close" }).click();
  await expect(review).toBeHidden();
  const files = page.getByRole("region", { name: "Files made from it" });
  const srt = files.getByRole("button", { name: "Download SRT" });
  await expect(srt).toBeVisible();
  const [download] = await Promise.all([page.waitForEvent("download"), srt.click()]);
  const { readFileSync } = await import("node:fs");
  expect(readFileSync(await download.path(), "utf8")).toBe(original);
  await expect(files.getByRole("button", { name: "Download MP4" })).toBeVisible();
  expect((await current()).version).toBe(latest.version);
});
