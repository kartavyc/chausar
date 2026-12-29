import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator, Page, TestInfo } from "@playwright/test";
import type { Asset, Clip, Cue, Render } from "../../src/contracts";
import { engineBinary } from "./engine";
import { test, expect, type Stage } from "./fixtures";

const local = fileURLToPath(new URL("../../../tools-local/ffmpeg/bin/ffmpeg", import.meta.url));
const bundled = join(dirname(engineBinary()), process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg");
const ffmpeg = process.env.CHAUSAR_FFMPEG ?? [bundled, local].find(existsSync) ?? "ffmpeg";
type Film = { id: string; version: number; body: { tracks: { clips: Clip[] }[]; captions: { cues: Cue[] } } };
function button(root: Page | Locator, name: string) {
  return root.getByRole("button", { name, exact: true });
}
const timeline = (page: Page) => page.getByRole("region", { name: "Timeline" });

async function recording(page: Page, app: Stage, info: TestInfo, long = false) {
  const ws = await app.workspace("Field study");
  // Three differently coloured takes and a silent audio track, all local.
  const source = info.outputPath("takes.mp4");
  execFileSync(
    ffmpeg,
    [
      "-y",
      "-nostdin",
      "-loglevel",
      "error",
      "-f",
      "lavfi",
      "-i",
      "color=c=blue:s=320x180:d=2[a];color=c=orange:s=320x180:d=2[b];color=c=teal:s=320x180:d=2[c];[a][b][c]concat=n=3:v=1:a=0",
      "-f",
      "lavfi",
      "-i",
      "anullsrc=r=44100:cl=mono",
      "-t",
      "6",
      "-c:v",
      "mpeg4",
      "-c:a",
      "aac",
      source,
    ],
    { timeout: 15000 },
  );
  const raw = (await app.call(
    "content.asset_import",
    { name: "Courtyard takes.mp4", base64: readFileSync(source).toString("base64") },
    ws,
  )) as { asset: Asset };
  const asset_id = raw.asset.id;
  await expect
    .poll(
      async () =>
        ((await app.call("content.asset_get", { id: asset_id }, ws)) as { asset: Asset }).asset.duration_ms,
      { timeout: 15000 },
    )
    .toBeGreaterThan(5500);
  const slices = long
    ? Array.from({ length: 48 }, (_, n) => ({
        in_ms: n % 2 ? 100 : 2200,
        out_ms: n === 47 ? 250 : n % 2 ? 1800 : 3800,
        text: "दृश्य " + (n + 1),
      }))
    : [
        { in_ms: 2400, out_ms: 3300, text: "Last light" },
        { in_ms: 500, out_ms: 1600, text: "Inside the courtyard" },
        { in_ms: 4500, out_ms: 5500, text: "The garden" },
      ];
  let start = 0;
  const cues: Cue[] = [];
  const clips = slices.map(({ in_ms, out_ms, text }, n) => {
    const start_ms = start;
    start += out_ms - in_ms;
    cues.push({ start_ms, end_ms: start, text });
    return { id: "cut" + n, asset_id, in_ms, out_ms, start_ms };
  });
  const body = {
    width: 320,
    height: 180,
    fps: 25,
    tracks: [{ id: "main", kind: "video", clips }],
    captions: { burn_in: false, cues },
  };
  const p = (await app.call(
    "content.project_save",
    { kind: "video", title: long ? "आँगन की सैर" : "Courtyard · Highlights", body },
    ws,
  )) as Film;
  const read = async () => (await app.call("content.project_get", { id: p.id }, ws)) as Film;
  const path = "/content/projects/" + p.id;
  await app.open(page, path, ws);
  return { ws, p, path, read };
}

async function find(page: Page, words: string) {
  await button(timeline(page), "Find clips").click();
  const search = page.getByLabel("Find by file, caption or time");
  await search.fill(words);
  await search.press("ArrowDown");
  await page.keyboard.press("Enter");
}
test("reopen a cut, remove one passage, check the saved preview and generated media, then undo and redo", async ({
  page,
  app,
}, info) => {
  test.setTimeout(100_000);
  await page.setViewportSize({ width: 1440, height: 1024 });
  const { ws, p, read } = await recording(page, app, info);
  const area = timeline(page);
  const edit = area.getByRole("form", { name: "Change the clip" });
  await expect(page.getByText("Separate captions · Last light", { exact: true })).toBeVisible();
  await find(page, "courtyard takes");
  await expect(edit).toBeFocused();
  await expect(area.getByRole("list", { name: "Picture" }).getByRole("img")).toHaveCount(0);
  await expect(area.getByRole("list", { name: "Picture" })).toContainText("Source at 00:02.400");
  await expect(page.getByRole("img", { name: /The video at/ })).toBeVisible();
  await expect(edit).toContainText("Source 00:02.400 to 00:03.300");
  await button(area, "Find clips").click();
  const search = page.getByLabel("Find by file, caption or time");
  await search.fill("inside the courtyard");
  await expect(area.getByRole("group", { name: "Find clips" })).toContainText(
    "Source 00:00.500 to 00:01.600",
  );
  await page.screenshot({ path: info.outputPath("find.png") });
  await search.press("Enter");
  await expect(page.getByRole("slider", { name: "Moment" })).toHaveValue("900");
  await expect(edit).toContainText("Source 00:00.500 to 00:01.600");
  await find(page, "00:02.400");
  const follow = edit.getByRole("checkbox", { name: "Move captions with Picture" });
  await follow.check();
  await button(edit, "Take the clip out").click();
  await expect(edit).toContainText("Moving 2 · Removing 1");
  await expect(edit).toContainText("00:00.000 – 00:01.100");
  await expect(edit).toContainText("Last light");
  await expect(edit).toContainText("Will be removed");
  await expect(read()).resolves.toEqual(p);
  await button(edit, "Save and remove one caption").scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("review.png") });
  await button(edit, "Save and remove one caption").click();
  const undo = button(area, "Undo clip edit");
  await expect(undo).toBeEnabled();
  const changed = await read();
  expect(changed.version).toBe(2);
  expect(changed.body.captions.cues).toEqual([
    { start_ms: 0, end_ms: 1100, text: "Inside the courtyard" },
    { start_ms: 1100, end_ms: 2100, text: "The garden" },
  ]);
  expect(changed.body.tracks[0]!.clips.map((c) => c.in_ms)).toEqual([500, 4500]);
  const video = (await app.call(
    "content.video_preview",
    { project_id: p.id, version: 2, at_ms: 200 },
    ws,
  )) as { frames: string[]; total_ms: number };
  expect(video.total_ms).toBe(2100);
  const preview = info.outputPath("preview.jpg");
  writeFileSync(preview, Buffer.from(video.frames[0]!, "base64"));
  const captions = page.getByRole("region", { name: "Captions" });
  await button(captions, "As an SRT file").click();
  await expect(captions.getByLabel("The captions file")).toHaveValue(
    /00:00:01,100 --> 00:00:02,100\nThe garden/,
  );
  const job = (await app.call(
    "content.render",
    { project_id: p.id, version: 2, format: "mp4" },
    ws,
  )) as Render;
  let result = job;
  await expect
    .poll(
      async () => {
        result = (await app.call("content.render_get", { id: job.id }, ws)) as Render;
        return ["done", "failed"].includes(result.state);
      },
      { timeout: 60000 },
    )
    .toBe(true);
  expect(result.state, result.error ?? "Video render").toBe("done");
  const link = (await app.call(
    "content.asset_link",
    { id: result.asset_id, minutes: 1, download: true },
    ws,
  )) as { url: string };
  expect(link.url.startsWith("/files/" + result.asset_id + "?")).toBeTruthy();
  const output = info.outputPath("recut.mp4");
  const response = await fetch(app.url + link.url, { redirect: "error" });
  expect(response.ok).toBe(true);
  writeFileSync(output, Buffer.from(await response.arrayBuffer()));
  function redMinusBlue(path: string, at: string) {
    const rgb = execFileSync(ffmpeg, [
      "-loglevel",
      "error",
      "-ss",
      at,
      "-i",
      path,
      "-frames:v",
      "1",
      "-vf",
      "scale=1:1",
      "-pix_fmt",
      "rgb24",
      "-f",
      "rawvideo",
      "pipe:1",
    ]);
    return rgb[0]! - rgb[2]!;
  }
  expect(redMinusBlue(preview, "0")).toBeLessThan(-180);
  expect(redMinusBlue(output, "0.4")).toBeLessThan(-180);
  expect(redMinusBlue(output, "1.7")).toBeGreaterThan(-155);
  await undo.click();
  await expect(button(area, "Redo clip edit")).toBeEnabled();
  expect((await read()).body).toEqual(p.body);
  await button(area, "Redo clip edit").click();
  await expect(undo).toBeEnabled();
  expect((await read()).body).toEqual(changed.body);
  await find(page, "inside");
  await expect(follow).toBeChecked();
  await edit.getByRole("radio", { name: "Speed" }).click();
  await edit.getByRole("spinbutton").fill("2");
  await button(edit, "Review clip change").click();
  await expect(edit).toContainText("00:00.550 – 00:01.550");
  await button(edit, "Save clip change").click();
  await expect.poll(async () => (await read()).body.captions.cues[1]?.start_ms).toBe(550);
  await page.reload();
  await find(page, "inside");
  await expect(follow).toBeChecked();
  await expect(undo).toHaveCount(0);
  await edit.getByRole("radio", { name: "Split" }).click();
  await page.getByRole("slider", { name: "Moment" }).press("ArrowRight");
  await button(edit, "Use playhead at 00:00.010").click();
  await expect(edit.getByRole("spinbutton")).toHaveValue("0.01");
  await button(edit, "Apply").click();
  await expect.poll(async () => (await read()).body.tracks[0]?.clips[1]?.in_ms).toBe(520);
});

test("a second editor cannot apply a stale caption plan or undo a different person's save", async ({
  page,
  app,
}, info) => {
  test.setTimeout(60000);
  const { ws, path, read } = await recording(page, app, info);
  const other = await page.context().newPage();
  await app.open(other, path, ws);
  const paste = other.getByRole("form", { name: "Add captions" });
  const pasted = "1\n00:00:00,000 --> 00:00:01,000\nUpdated elsewhere\n";
  const burn = paste.getByRole("checkbox", { name: "Draw them into the picture" });
  await expect(burn).not.toBeChecked();
  await burn.check();
  await paste.getByLabel("Captions as SRT or VTT").fill(pasted);
  await find(page, "Last light");
  const edit = timeline(page).getByRole("form", { name: "Change the clip" });
  await edit.getByRole("checkbox", { name: "Move captions with Picture" }).check();
  await button(edit, "Take the clip out").click();
  await button(edit, "Save and remove one caption").click();
  await expect(button(timeline(page), "Undo clip edit")).toBeEnabled();
  await expect(paste).toContainText("Version 1 has changed");
  await expect(button(paste, "Add the captions")).toBeDisabled();
  await expect(paste.getByLabel("Captions as SRT or VTT")).toHaveValue(pasted);
  await find(page, "inside");
  await button(edit, "Take the clip out").click();
  await expect(button(edit, "Save and remove one caption")).toBeEnabled();
  await button(paste, "Use these captions on version 2").click();
  await expect(burn).toBeChecked();
  await button(paste, "Add the captions").click();
  await expect(timeline(page)).toContainText("The video changed");
  await expect(button(timeline(page), "Undo clip edit")).toHaveCount(0);
  await expect(button(page, "Save and remove one caption")).toHaveCount(0);
  const latest = await read();
  expect(latest.version).toBe(3);
  expect(latest.body.captions.cues[0]!.text).toBe("Updated elsewhere");
  expect(latest.body.tracks[0]!.clips.length).toBe(2);
  expect(latest.body.captions).toMatchObject({ burn_in: true });
  const draft = page.getByRole("region", { name: "Draft preview" });
  await expect(draft).not.toContainText("Separate captions");
  const frame = (await app.call("content.frame", { project_id: latest.id, version: 3, at_ms: 300 }, ws)) as {
    png_base64: string;
  };
  const png = info.outputPath("burned.png");
  writeFileSync(png, Buffer.from(frame.png_base64, "base64"));
  const rgb = execFileSync(ffmpeg, [
    "-loglevel",
    "error",
    "-i",
    png,
    "-pix_fmt",
    "rgb24",
    "-f",
    "rawvideo",
    "pipe:1",
  ]);
  // White burned letters over the solid blue take.
  expect(rgb.some((r, i) => i % 3 === 0 && r > 215 && rgb[i + 1]! > 215 && rgb[i + 2]! > 215)).toBeTruthy();
  await page.screenshot({ path: info.outputPath("conflict.png") });
  await other.close();
});
test("a narrow Hindi clip search can reach a tiny late clip, with no timeline overflow", async ({
  page,
  app,
}, info) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await recording(page, app, info, true);
  const panel = page.getByRole("region", { name: "टाइमलाइन" });
  await button(panel, "क्लिप ढूँढें").click();
  const field = page.getByLabel("फ़ाइल, कैप्शन या समय से ढूँढें");
  await field.fill("दृश्य 48");
  await expect(panel).toContainText("00:00.100 से 00:00.250");
  await page.screenshot({ path: info.outputPath("find-hi.png") });
  await field.press("Enter");
  await expect(panel.getByRole("form")).toBeFocused();
  const lane = panel.getByRole("list", { name: "तस्वीर" });
  expect(await lane.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBeTruthy();
  await panel.getByRole("checkbox", { name: /कैप्शन का समय बदलें/ }).check();
  await button(panel, "क्लिप हटाएँ").click();
  await expect(button(panel, "सहेजें और एक कैप्शन हटाएँ")).toBeEnabled();
  await expect(panel).toContainText("दृश्य 48");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
  await page.screenshot({ path: info.outputPath("review-hi.png") });
});

test("fixed timing, cancelled removal and a full tab store keep the editor's choice explicit", async ({
  page,
  app,
}, info) => {
  await page.addInitScript(() => {
    const write = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) {
      if (key.includes("video-caption-track")) throw new DOMException("No space", "QuotaExceededError");
      write.call(this, key, value);
    };
  });
  const { p, read } = await recording(page, app, info);
  await find(page, "last light");
  const edit = timeline(page).getByRole("form", { name: "Change the clip" });
  const link = edit.getByRole("checkbox", { name: "Move captions with Picture" });
  await button(edit, "Take the clip out").click();
  await expect(edit).toContainText("All captions will keep their times");
  await button(edit, "Back to clip").click();
  await link.check();
  await expect(edit).toContainText("This timing choice will reset on reload.");
  await find(page, "inside");
  await expect(link).toBeChecked();
  await edit.getByRole("spinbutton").fill("0.8");
  await button(edit, "Review clip change").click();
  await expect(edit).toContainText("This change crosses a caption");
  await expect(button(edit, "Save clip change")).toBeDisabled();
  await button(edit, "Back to clip").click();
  await expect(link).toBeChecked();
  await expect(read()).resolves.toEqual(p);
});

test("trim both source edges and close later gaps in one undoable change", async ({ page, app }, info) => {
  const { read } = await recording(page, app, info);
  const area = timeline(page);
  await area
    .getByRole("list", { name: "Picture" })
    .getByRole("button", { name: /^Clip 1,/ })
    .click();
  const edit = area.getByRole("form", { name: "Change the clip" });
  await edit.getByRole("radio", { name: "Source range" }).click();
  await edit.getByLabel("Source start in seconds").fill("2.5");
  await edit.getByLabel("Source end in seconds").fill("7");
  await expect(edit.getByText(/Choose a range within/)).toBeVisible();
  await edit.getByLabel("Source end in seconds").fill("3.1");
  await edit.getByRole("checkbox", { name: "Shift later clips on this track" }).check();
  await button(edit, "Apply").click();
  await expect
    .poll(async () => (await read()).body.tracks[0]!.clips)
    .toMatchObject([{ in_ms: 2500, out_ms: 3100, start_ms: 0 }, { start_ms: 600 }, { start_ms: 1700 }]);
  await button(area, "Undo clip edit").click();
  await expect
    .poll(async () => (await read()).body.tracks[0]!.clips)
    .toMatchObject([{ in_ms: 2400, out_ms: 3300, start_ms: 0 }, { start_ms: 900 }, { start_ms: 2000 }]);
});

test("the library can reopen an existing cut or start a separate project with the same original", async ({
  page,
  app,
}, info) => {
  const { ws, p, read } = await recording(page, app, info);
  const original = p.body.tracks[0]!.clips[0]!.asset_id!;
  const asset = async () =>
    ((await app.call("content.asset_get", { id: original }, ws)) as { asset: Asset }).asset;
  const hash = (await asset()).sha256;
  await app.open(page, "/content?view=library", ws);
  await button(page, "Open Courtyard takes.mp4").click();
  const details = page.getByRole("dialog", { name: "Courtyard takes.mp4" });
  await details.getByText("Projects using this file (1)").click();
  await expect(button(details, "Courtyard · Highlights")).toBeVisible();
  await page.keyboard.press("Escape");
  await button(page, "Edit video").click();
  const form = page.getByRole("dialog", { name: "New video" });
  await expect(form.getByRole("checkbox", { name: "Courtyard takes.mp4" })).toBeChecked();
  await expect(form.getByLabel("Name", { exact: true })).toHaveValue("Courtyard takes");
  await button(form, "Make the video").click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  expect(id).not.toBe(p.id);
  const newCut = (await app.call("content.project_get", { id }, ws)) as Film;
  expect(newCut.body.tracks[0]!.clips).toMatchObject([{ asset_id: original, start_ms: 0 }]);
  expect((await asset()).sha256).toBe(hash);
  expect(await read()).toEqual(p);
});
