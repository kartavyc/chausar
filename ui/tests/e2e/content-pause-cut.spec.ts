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

type Film = {
  id: string;
  version: number;
  body: { tracks: { id: string; clips: Clip[] }[]; captions?: { cues: Cue[]; burn_in: boolean } | null };
};

function button(root: Page | Locator, name: string) {
  return root.getByRole("button", { name, exact: true });
}

async function syntheticVideo(app: Stage, info: TestInfo, ws: string) {
  // 0..1.2s blue (spoken 1), 1.2..3.6s red (long pause), 3.6..4.8s green (spoken 2), 4.8..6.0s yellow (trailing pause).
  const source = info.outputPath("pauses.mp4");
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
      "color=c=blue:s=320x180:d=1.2[a];color=c=red:s=320x180:d=2.4[b];color=c=green:s=320x180:d=1.2[c];color=c=yellow:s=320x180:d=1.2[d];[a][b][c][d]concat=n=4:v=1:a=0",
      "-f",
      "lavfi",
      "-i",
      "sine=frequency=440:duration=6",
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
    { name: "Studio talk.mp4", base64: readFileSync(source).toString("base64") },
    ws,
  )) as { asset: Asset };
  const assetId = raw.asset.id;
  await expect
    .poll(
      async () =>
        ((await app.call("content.asset_get", { id: assetId }, ws)) as { asset: Asset }).asset.duration_ms ??
        0,
      { timeout: 15000 },
    )
    .toBeGreaterThan(5500);
  return assetId;
}

function pixelRgb(path: string, at: string): [number, number, number] {
  const rgb = execFileSync(
    ffmpeg,
    [
      "-nostdin",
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
    ],
    { timeout: 15000 },
  );
  return [rgb[0]!, rgb[1]!, rgb[2]!];
}

test("trim long pauses with review, preview, aligned captions, real MP4 export, and undo/redo", async ({
  page,
  app,
}, info) => {
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1440, height: 1024 });
  const ws = await app.workspace("Pause workshop");
  const assetId = await syntheticVideo(app, info, ws);

  const initialCues: Cue[] = [
    { start_ms: 200, end_ms: 1100, text: "First point" },
    { start_ms: 3700, end_ms: 4700, text: "Second point" },
  ];
  const initialBody = {
    width: 320,
    height: 180,
    fps: 25,
    tracks: [
      {
        id: "main",
        kind: "video",
        clips: [{ id: "c1", asset_id: assetId, start_ms: 0, in_ms: 0, out_ms: 6000 }],
      },
    ],
    captions: { burn_in: false, cues: initialCues },
  };
  const project = (await app.call(
    "content.project_save",
    { kind: "video", title: "Studio talk · Rough cut", body: initialBody },
    ws,
  )) as Film;
  const read = async () => (await app.call("content.project_get", { id: project.id }, ws)) as Film;

  await app.open(page, "/content/projects/" + project.id, ws);
  const timeline = page.getByRole("region", { name: "Timeline" });
  await button(timeline, "Trim pauses").click();

  const dialog = page.getByRole("dialog", { name: "Trim long pauses" });
  await expect(dialog).toContainText("Gaps between captions may still contain sound");
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("Cutting 2 of 2");
  await expect(dialog).toContainText("First point → Second point");
  await expect(dialog).toContainText("After: Second point");
  await expect(dialog).toContainText("00:06.000 → 00:02.460");

  // Preview pause 1 in the dialog's draft player.
  await dialog.getByRole("button", { name: "Check pause 1" }).click();
  await expect(dialog.getByRole("slider", { name: "Moment" })).toHaveValue("870");
  await expect(dialog.getByRole("img", { name: /The video at/ })).toBeVisible();

  // Review shifted caption timings before committing.
  await dialog.getByRole("radio", { name: "Caption times (1)" }).click();
  await expect(dialog).toContainText("2 · Second point");
  await expect(dialog).toContainText("00:03.700 – 00:04.700");
  await expect(dialog).toContainText("→ 00:01.340 – 00:02.340");

  // Toggle pause 2 off and back on to verify selective review.
  await dialog.getByRole("radio", { name: "Pauses (2)" }).click();
  const pause2 = dialog.getByRole("checkbox", { name: "Cut pause 2" });
  await pause2.uncheck();
  await expect(dialog).toContainText("Cutting 1 of 2");
  await expect(button(dialog, "Cut one pause")).toBeEnabled();
  await pause2.check();
  await expect(dialog).toContainText("Cutting 2 of 2");
  await button(dialog, "Cut 2 pauses").click();

  await expect(dialog).toHaveCount(0);
  const undo = button(timeline, "Undo clip edit");
  await expect(undo).toBeEnabled();

  const trimmed = await read();
  expect(trimmed.version).toBe(2);
  expect(trimmed.body.tracks[0]?.clips).toMatchObject([
    { id: "c1", asset_id: assetId, start_ms: 0, in_ms: 0, out_ms: 1220 },
    { id: "c1-p2", asset_id: assetId, start_ms: 1220, in_ms: 3580, out_ms: 4820 },
  ]);
  expect(trimmed.body.captions?.cues).toEqual([
    { start_ms: 200, end_ms: 1100, text: "First point" },
    { start_ms: 1340, end_ms: 2340, text: "Second point" },
  ]);

  // Verify draft playback uses the tightened duration.
  const preview = (await app.call(
    "content.video_preview",
    { project_id: project.id, version: 2, at_ms: 0 },
    ws,
  )) as { total_ms: number; frames: string[] };
  expect(preview.total_ms).toBe(2460);
  expect(preview.frames.length).toBeGreaterThan(0);

  // Verify exported SRT matches the aligned captions.
  const captions = page.getByRole("region", { name: "Captions" });
  await button(captions, "As an SRT file").click();
  await expect(captions.getByLabel("The captions file")).toHaveValue(
    /00:00:01,340 --> 00:00:02,340\nSecond point/,
  );

  // Real MP4 render via FFmpeg and pixel verification: blue then green, with red silence gone.
  const job = (await app.call(
    "content.render",
    { project_id: project.id, version: 2, format: "mp4" },
    ws,
  )) as Render;
  let result = job;
  await expect
    .poll(
      async () => {
        result = (await app.call("content.render_get", { id: job.id }, ws)) as Render;
        return ["done", "failed"].includes(result.state);
      },
      { timeout: 65_000 },
    )
    .toBe(true);
  expect(result.state, result.error ?? "MP4 render").toBe("done");

  await expect
    .poll(
      async () =>
        ((await app.call("content.asset_get", { id: result.asset_id! }, ws)) as { asset: Asset }).asset.meta
          .has_audio,
      { timeout: 15_000 },
    )
    .toBeTruthy();
  const rendered = ((await app.call("content.asset_get", { id: result.asset_id! }, ws)) as { asset: Asset })
    .asset;
  expect(Math.abs((rendered.duration_ms ?? 0) - 2460)).toBeLessThan(180);

  const link = (await app.call(
    "content.asset_link",
    { id: rendered.id, minutes: 1, download: true },
    ws,
  )) as { url: string };
  const response = await fetch(app.url + link.url, { redirect: "error" });
  expect(response.ok).toBe(true);
  const outputPath = info.outputPath("trimmed.mp4");
  writeFileSync(outputPath, Buffer.from(await response.arrayBuffer()));

  const [r1, g1, b1] = pixelRgb(outputPath, "0.5");
  expect(b1 - r1).toBeGreaterThan(120); // Blue during First point
  expect(b1 - g1).toBeGreaterThan(120);

  const [r2, g2, b2] = pixelRgb(outputPath, "1.8");
  expect(g2 - r2).toBeGreaterThan(80); // Green during Second point (red pause removed)
  expect(g2 - b2).toBeGreaterThan(80);

  // Undo restores original uncut clip and caption timings; Redo reapplies pause cut.
  await undo.click();
  await expect(button(timeline, "Redo clip edit")).toBeEnabled();
  const undone = await read();
  expect(undone.body.tracks[0]?.clips).toHaveLength(1);
  expect(undone.body.captions?.cues).toEqual(initialCues);

  await button(timeline, "Redo clip edit").click();
  await expect(undo).toBeEnabled();
  const redone = await read();
  expect(redone.body.tracks[0]?.clips).toHaveLength(2);
  expect(redone.body.captions?.cues).toEqual(trimmed.body.captions?.cues);
});

test("Hindi narrow view guards missing captions and blocks stale saves after a concurrent edit", async ({
  page,
  app,
}, info) => {
  test.setTimeout(70_000);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));

  const ws = await app.workspace("हिंदी संपादन");
  const assetId = await syntheticVideo(app, info, ws);
  const project = (await app.call(
    "content.project_save",
    {
      kind: "video",
      title: "स्टूडियो चर्चा",
      body: {
        width: 320,
        height: 180,
        fps: 25,
        tracks: [
          {
            id: "main",
            kind: "video",
            clips: [{ id: "c1", asset_id: assetId, start_ms: 0, in_ms: 0, out_ms: 6000 }],
          },
        ],
        captions: null,
      },
    },
    ws,
  )) as Film;

  await app.open(page, "/content/projects/" + project.id, ws);
  const timeline = page.getByRole("region", { name: "टाइमलाइन" });
  const trimBtn = button(timeline, "लंबी चुप्पी हटाएँ");
  await expect(trimBtn).toHaveAttribute("aria-disabled", "true");

  // Add Hindi captions and open the pause review dialog.
  await app.call(
    "content.captions_import",
    {
      project_id: project.id,
      expected_version: 1,
      text: "1\n00:00:00,200 --> 00:00:01,100\nपहली बात\n\n2\n00:00:03,700 --> 00:00:04,700\nदूसरी बात\n",
      burn_in: true,
    },
    ws,
  );
  await page.reload();
  await expect(trimBtn).not.toHaveAttribute("aria-disabled", "true");
  await trimBtn.click();

  const dialog = page.getByRole("dialog", { name: "लंबी चुप्पी हटाएँ" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("पहली बात → दूसरी बात");
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  // Concurrent save from another editor makes this dialog stale and blocks saving.
  await app.call(
    "content.captions_import",
    {
      project_id: project.id,
      expected_version: 2,
      text: "1\n00:00:00,000 --> 00:00:02,000\nनया कैप्शन\n",
      burn_in: true,
    },
    ws,
  );
  await expect(dialog.getByRole("alert")).toContainText("यह ड्राफ़्ट बदल गया है");
  await expect(button(dialog, "2 चुप्पी हटाएँ")).toBeDisabled();
});
