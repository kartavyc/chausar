import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { engineBinary } from "./engine";
import { test, expect } from "./fixtures";
import type { Asset, Clip, Render, Cue } from "../../src/contracts";

const local = fileURLToPath(new URL("../../../tools-local/ffmpeg/bin/ffmpeg", import.meta.url));
const bundled = join(dirname(engineBinary()), process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg");
const ffmpeg = process.env.CHAUSAR_FFMPEG ?? [bundled, local].find(existsSync) ?? "ffmpeg";

test("cut spoken passages into a separate video with corrected captions, order and sound", async ({
  app,
  page,
}, info) => {
  test.setTimeout(120000);
  const ws = await app.workspace("Video workshop");
  await app.open(page, "/content", ws);
  // A generated canvas and a low test tone, no camera, microphone, network or personal files.
  const recording = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const draw = canvas.getContext("2d")!;
    const audio = new AudioContext();
    const tone = audio.createOscillator();
    const vol = audio.createGain();
    vol.gain.value = 0.05;
    const output = audio.createMediaStreamDestination();
    tone.connect(vol).connect(output);
    tone.start();
    const stream = canvas.captureStream(20);
    stream.addTrack(output.stream.getAudioTracks()[0]!);
    const rec = new MediaRecorder(stream, { mimeType: "video/webm;codecs=vp8,opus" });
    const data: Blob[] = [];
    rec.ondataavailable = (e) => data.push(e.data);
    const stopped = new Promise<void>((done) => (rec.onstop = () => done()));
    rec.start();
    const start = performance.now();
    while (performance.now() - start < 3500) {
      const s = (performance.now() - start) / 1000;
      draw.fillStyle = s < 1.7 ? "#1a5fb3" : "#c45810";
      draw.fillRect(0, 0, 320, 180);
      draw.font = "bold 28px sans-serif";
      draw.fillStyle = "#ffffff";
      draw.fillText(s < 1.7 ? "First take" : "Result", 25, 86);
      draw.fillRect(0, 170, s * 90, 10);
      await new Promise((done) => setTimeout(done, 45));
    }
    rec.stop();
    await stopped;
    stream.getTracks().forEach((t) => t.stop());
    await audio.close();
    return Array.from(new Uint8Array(await new Blob(data).arrayBuffer()));
  });
  const raw = info.outputPath("raw.webm"),
    file = info.outputPath("recording.webm");
  writeFileSync(raw, Buffer.from(recording));
  execFileSync(ffmpeg, ["-nostdin", "-loglevel", "error", "-i", raw, "-c", "copy", file], { timeout: 10000 });
  const src = (await app.call(
    "content.asset_import",
    { name: "Lesson.webm", base64: readFileSync(file).toString("base64"), tags: [] },
    ws,
  )) as { asset: Asset };
  const read = async (id: string) =>
    ((await app.call("content.asset_get", { id }, ws)) as { asset: Asset }).asset;
  await expect
    .poll(async () => (await read(src.asset.id)).duration_ms ?? 0, { timeout: 20000 })
    .toBeGreaterThan(3000);
  await page
    .getByRole("region", { name: "Create content" })
    .getByRole("button", { name: "More tools" })
    .click();
  await page
    .getByRole("dialog", { name: "More tools" })
    .getByRole("button", { name: "Cut from words", exact: true })
    .click();
  const dialog = page.getByRole("dialog", { name: "Cut from words" });
  await dialog.getByRole("checkbox", { name: "Lesson.webm" }).click();
  const input = dialog.getByLabel("Captions as SRT or VTT");
  await expect(input).toBeVisible();
  await expect(dialog.locator("video")).toBeVisible();
  await page.screenshot({ path: info.outputPath("import.png") });
  await input.fill("00:00:00,100 --> 00:00:40,200\nToo long");
  await dialog.getByRole("button", { name: "Read captions" }).click();
  await expect(dialog.getByRole("alert")).toContainText("Check the times");
  await input.fill(
    "1\n00:00:00,100 --> 00:00:01,100\nWhat changed?\n\n2\n00:00:01,200 --> 00:00:01,800\nSkip this part\n\n3\n00:00:02,000 --> 00:00:02,900\nShow the result",
  );
  await dialog.getByRole("button", { name: "Read captions" }).click();
  await dialog.getByRole("button", { name: "Keep line 1" }).click();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page
    .getByRole("dialog", { name: "Discard this cut?" })
    .getByRole("button", { name: "Cancel" })
    .click();
  await expect(dialog.getByRole("button", { name: "Remove line 1" })).toBeVisible();
  const search = dialog.getByLabel("Find a line");
  await search.fill("result");
  await expect(dialog.getByText("What changed?")).toHaveCount(0);
  await dialog.getByRole("button", { name: "Keep line 3" }).click();
  await dialog.getByRole("radio", { name: "Edit order and words" }).click();
  await dialog.getByRole("button", { name: "Move line 3 earlier" }).click();
  await dialog.getByLabel("Caption 1").fill("पहले नतीजा");
  await dialog.getByRole("radio", { name: "1:1", exact: true }).click();
  await dialog.getByRole("button", { name: "Change video" }).scrollIntoViewIfNeeded();
  await dialog.getByRole("button", { name: "Play selections" }).click();
  await expect
    .poll(() => dialog.locator("video").evaluate((v: HTMLVideoElement) => v.currentTime))
    .toBeGreaterThanOrEqual(2);
  await expect(dialog.getByRole("button", { name: "Play selections" })).toBeVisible({ timeout: 8000 });
  await page.screenshot({ path: info.outputPath("desktop.png") });
  await page.setViewportSize({ width: 375, height: 790 });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Change video" }).scrollIntoViewIfNeeded();
  expect(
    await dialog.evaluate((d) =>
      [...d.querySelectorAll("fieldset")].every((el) => el.scrollWidth <= el.clientWidth + 1),
    ),
  ).toBe(true);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  await app.call("content.asset_archive", { id: src.asset.id }, ws);
  await dialog.getByRole("button", { name: "Save new video" }).click();
  await expect(dialog.getByText("The recording changed. Choose the video again.")).toBeVisible();
  await expect(dialog.getByLabel("Caption 1")).toHaveValue("पहले नतीजा");
  await app.call("content.asset_restore", { id: src.asset.id }, ws);
  await dialog.getByRole("button", { name: "Save new video" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  const p = (await app.call("content.project_get", { id }, ws)) as {
    body: { tracks: { clips: Clip[] }[]; captions: { cues: Cue[] } };
  };
  expect(p.body.tracks[0]?.clips).toMatchObject([
    { asset_id: src.asset.id, in_ms: 2000, out_ms: 2900, start_ms: 0 },
    { asset_id: src.asset.id, in_ms: 100, out_ms: 1100, start_ms: 900 },
  ]);
  expect(p.body.captions.cues).toEqual([
    { start_ms: 0, end_ms: 900, text: "पहले नतीजा" },
    { start_ms: 900, end_ms: 1900, text: "What changed?" },
  ]);
  const captions = (await app.call("content.captions_export", { project_id: id, format: "srt" }, ws)) as {
    text: string;
  };
  expect(captions.text).toContain("00:00:00,900 --> 00:00:01,900");
  expect(captions.text).not.toContain("Skip this part");
  expect((await read(src.asset.id)).sha256).toBe(src.asset.sha256);
  const job = (await app.call("content.render", { project_id: id, format: "mp4" }, ws)) as Render;
  let result = job;
  await expect
    .poll(
      async () => {
        result = (await app.call("content.render_get", { id: job.id }, ws)) as Render;
        return ["done", "failed"].includes(result.state);
      },
      { timeout: 65000 },
    )
    .toBe(true);
  expect(result.state, result.error ?? "render failed").toBe("done");
  await expect
    .poll(async () => (await read(result.asset_id!)).meta.has_audio, { timeout: 15000 })
    .toBeTruthy();
  const final = await read(result.asset_id!);
  // Check actual frames as well as the timeline JSON. Orange must precede blue.
  const link = (await app.call("content.asset_link", { id: final.id, minutes: 1, download: true }, ws)) as {
    url: string;
  };
  expect(link.url.startsWith("/files/" + final.id + "?")).toBe(true);
  const bytes = await fetch(app.url + link.url, { redirect: "error" });
  expect(bytes.ok).toBe(true);
  const saved = info.outputPath("cut.mp4");
  writeFileSync(saved, Buffer.from(await bytes.arrayBuffer()));
  function redMinusBlue(at: string) {
    const rgb = execFileSync(
      ffmpeg,
      [
        "-nostdin",
        "-loglevel",
        "error",
        "-ss",
        at,
        "-i",
        saved,
        "-frames:v",
        "1",
        "-vf",
        "crop=20:20:720:410,scale=1:1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-",
      ],
      { timeout: 15000 },
    );
    return rgb[0]! - rgb[2]!;
  }
  expect(redMinusBlue("0.4")).toBeGreaterThan(70);
  expect(redMinusBlue("1.5")).toBeLessThan(-70);
  expect(final.width).toBe(1080);
  expect(final.height).toBe(1080);
  expect(Math.abs((final.duration_ms ?? 0) - 1900)).toBeLessThan(100);
});
