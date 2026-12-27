import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { engineBinary } from "./engine";
import type { Asset, Clip, Render } from "../../src/contracts";
import { test, expect } from "./fixtures";
import { picture } from "./pictures";

const local = fileURLToPath(new URL("../../../tools-local/ffmpeg/bin/ffmpeg", import.meta.url));
const bundled = join(dirname(engineBinary()), process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg");
const ffmpeg = process.env.CHAUSAR_FFMPEG ?? [bundled, local].find(existsSync) ?? "ffmpeg";

test("mix a photo and a video, add independent soundtrack layers, adjust the mix and render", async ({
  page,
  app,
}, info) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("Media test");
  await picture(app.call, ws, "still.png");
  // A solid colour, unvoiced noise and silence. No network, customer files or paid services.
  async function generate(name: string, source: string, codec: string[]) {
    const path = info.outputPath(name);
    execFileSync(ffmpeg, ["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", source, ...codec, path], {
      timeout: 10000,
    });
    const imported = (await app.call(
      "content.asset_import",
      { name, base64: readFileSync(path).toString("base64"), tags: [] },
      ws,
    )) as { asset: Asset };
    const id = imported.asset.id;
    await expect
      .poll(
        async () => ((await app.call("content.asset_get", { id }, ws)) as { asset: Asset }).asset.duration_ms,
        { timeout: 20000 },
      )
      .toBeTruthy();
    return id;
  }
  const video = await generate("cyan.mp4", "color=c=cyan:s=160x120:d=1.2", ["-c:v", "mpeg4"]);
  const narration = await generate("voice.wav", "anullsrc=r=44100:cl=mono", ["-t", "0.8"]);
  const music = await generate("bed.wav", "anoisesrc=color=pink:amplitude=0.05:duration=3", []);
  await app.open(page, "/content?view=projects", ws);
  await page.getByRole("button", { name: "New", exact: true }).click();
  await page.getByRole("menuitem", { name: "Video editor" }).click();
  const form = page.getByRole("dialog", { name: "New video" });
  await form.getByLabel("Name", { exact: true }).fill("Storyboard");
  await form.getByRole("checkbox", { name: "still.png" }).click();
  await form.getByRole("spinbutton", { name: "Seconds for each picture" }).fill("1");
  await form.getByRole("radio", { name: "Video", exact: true }).click();
  await form.getByRole("checkbox", { name: "cyan.mp4" }).click();
  await form.getByRole("button", { name: "Move cyan.mp4 earlier" }).click();
  const rows = form.getByRole("list", { name: "Clip order" }).getByRole("listitem");
  await expect(rows.first()).toContainText("cyan.mp4");
  await form.getByRole("radio", { name: "Narration" }).click();
  await form.getByRole("checkbox", { name: "voice.wav" }).click();
  await form.getByRole("radio", { name: "Music" }).click();
  await form.getByRole("checkbox", { name: "bed.wav" }).click();
  await form.getByRole("button", { name: "Remove bed.wav" }).click();
  await expect(rows).toHaveCount(3);
  await form.getByRole("checkbox", { name: "bed.wav" }).click();
  await expect(rows).toHaveCount(4);
  await form.getByRole("button", { name: "Preview voice.wav" }).click();
  const listen = page.getByRole("dialog", { name: "voice.wav" });
  await expect(listen.locator("audio")).toHaveAttribute("src", /^blob:/);
  await page.keyboard.press("Escape");
  await expect(listen).toBeHidden();
  await page.screenshot({ path: info.outputPath("setup.png") });
  await form.getByRole("button", { name: "Make the video" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  const tracks = async () =>
    (
      (await app.call("content.project_get", { id }, ws)) as {
        body: { tracks: { kind: string; volume: number; clips: Clip[] }[] };
      }
    ).body.tracks;
  expect(await tracks()).toMatchObject([
    { kind: "video", clips: [{ asset_id: video }, { start_ms: 800, duration_ms: 1000 }] },
    { kind: "voiceover", clips: [{ asset_id: narration }] },
    { kind: "music", clips: [{ asset_id: music }] },
  ]);
  expect((await tracks())[2]?.volume).toBeCloseTo(0.6);
  const cut = page.getByRole("region", { name: "Timeline" });
  await expect(
    cut.getByRole("list", { name: "Picture" }).getByRole("button", { name: "Clip 1, from 0.0 s to 1.2 s" }),
  ).toBeVisible();
  await cut.getByRole("slider", { name: "Volume for Music" }).press("ArrowLeft");
  await cut.getByRole("button", { name: "Save volume" }).click();
  await expect.poll(async () => (await tracks()).find((x) => x.kind === "music")?.volume).toBeCloseTo(0.59);
  await expect(cut.getByRole("button", { name: "Save volume" })).toBeHidden();
  await page.screenshot({ path: info.outputPath("timeline.png") });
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
  await page.getByRole("button", { name: "Play exported video" }).click();
  await expect(page.getByRole("dialog").locator("video")).toHaveAttribute("src", /^blob:/);
  await page.keyboard.press("Escape");
  await expect
    .poll(
      async () =>
        ((await app.call("content.asset_get", { id: result.asset_id }, ws)) as { asset: Asset }).asset.meta
          .has_audio,
      { timeout: 15000 },
    )
    .toBe(true);
  await cut
    .getByRole("list", { name: "Picture" })
    .getByRole("button", { name: /^Clip 1,/ })
    .click();
  await cut.getByRole("button", { name: "Take the clip out" }).click();
  await expect
    .poll(async () => (await tracks())[0]?.clips)
    .toMatchObject([{ start_ms: 0, transition: null }]);
  await cut.getByRole("button", { name: "Add a clip" }).click();
  const add = page.getByRole("dialog", { name: "Add a clip" });
  await add.getByRole("checkbox", { name: "cyan.mp4" }).click();
  await add.getByRole("button", { name: "Add at 1.0 s" }).click();
  await expect
    .poll(async () => (await tracks())[0]?.clips[1])
    .toMatchObject({ asset_id: video, start_ms: 1000 });
});
