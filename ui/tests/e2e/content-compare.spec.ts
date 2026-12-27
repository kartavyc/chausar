import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test, expect } from "./fixtures";
import { engineBinary } from "./engine";
const bundled = join(dirname(engineBinary()), process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg");
const local = fileURLToPath(new URL("../../../tools-local/ffmpeg/bin/ffmpeg", import.meta.url));
const ffmpeg = process.env.CHAUSAR_FFMPEG ?? [bundled, local].find(existsSync) ?? "ffmpeg";

test("review two cuts together, switch sound, annotate the longer ending and export feedback", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Design reviews");
  await app.open(page, "/content?view=library", ws);
  for (const [index, title] of ["Terrace", "Garden"].entries()) {
    const bytes = await page.evaluate(
      async ({ index, title }) => {
        const canvas = document.createElement("canvas");
        canvas.width = 480;
        canvas.height = 270;
        const ctx = canvas.getContext("2d")!;
        const stream = canvas.captureStream(15);
        const recorder = new MediaRecorder(stream, { mimeType: "video/webm;codecs=vp8" });
        const chunks: Blob[] = [];
        recorder.ondataavailable = (e) => chunks.push(e.data);
        const done = new Promise<void>((resolve) => (recorder.onstop = () => resolve()));
        const start = performance.now();
        recorder.start();
        while (performance.now() - start < 1800 + index * 1400) {
          ctx.fillStyle = index ? "#11483f" : "#18345a";
          ctx.fillRect(0, 0, 480, 270);
          ctx.fillStyle = "#fff";
          ctx.font = "bold 38px sans-serif";
          ctx.fillText(title, 26, 140);
          ctx.fillStyle = "#a0e6b4";
          ctx.fillRect(0, 260, (performance.now() - start) / 7, 10);
          await new Promise((done) => setTimeout(done, 65));
        }
        recorder.stop();
        await done;
        stream.getTracks().forEach((x) => x.stop());
        return Array.from(new Uint8Array(await new Blob(chunks).arrayBuffer()));
      },
      { index, title },
    );
    const raw = info.outputPath(title + "-raw.webm"),
      file = info.outputPath(title + ".webm");
    writeFileSync(raw, Buffer.from(bytes));
    execFileSync(ffmpeg, ["-nostdin", "-loglevel", "error", "-i", raw, "-c", "copy", file], {
      timeout: 10000,
    });
    await app.call(
      "content.asset_import",
      { name: title + ".webm", base64: readFileSync(file).toString("base64"), tags: [] },
      ws,
    );
  }
  await page.getByRole("button", { name: "Compare Terrace.webm" }).click();
  const dialog = page.getByRole("dialog", { name: "Compare cuts" });
  await expect(dialog.getByRole("checkbox", { name: "Terrace.webm" })).toHaveCount(0);
  await dialog.getByRole("checkbox", { name: "Garden.webm" }).click();
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await button("Play both").click();
  const state = () =>
    dialog.locator("video").evaluateAll((v) =>
      (v as HTMLVideoElement[]).map((el) => ({
        ms: el.currentTime * 1000,
        muted: el.muted,
        paused: el.paused,
      })),
    );
  await expect.poll(async () => (await state()).every((x) => x.ms > 120 && !x.paused)).toBe(true);
  await button("Listen to B").click();
  await button("Pause").click();
  const [a, b] = await state();
  expect(a?.muted).toBe(true);
  expect(b?.muted).toBe(false);
  expect(Math.abs(a!.ms - b!.ms)).toBeLessThan(150);
  await dialog.getByRole("textbox").fill("Lead with the garden.");
  await button("Keep note").click();
  await page.screenshot({ path: info.outputPath("together.png") });
  await button("Play both").click();
  await expect(button("Play ending")).toBeVisible();
  await button("Play ending").click();
  await expect(button("Play both")).toBeVisible();
  expect((await state())[1]!.ms).toBeGreaterThan(2500);
  await dialog.getByRole("textbox").fill("थोड़ा छोटा करें");
  await button("Keep note").click();
  await dialog
    .getByRole("button", { name: /^B · 00:/ })
    .first()
    .click();
  expect((await state())[1]!.ms).toBeLessThan(1700);
  const waiting = page.waitForEvent("download");
  await button("Download notes").click();
  const text = readFileSync(await (await waiting).path(), "utf8");
  expect(text).toContain("Terrace.webm");
  expect(text).toContain("Garden.webm");
  expect(text).toMatch(/B · 00:0\d\.\d{3}  Lead with the garden\./);
  expect(text).toContain("थोड़ा छोटा करें");
  await page.setViewportSize({ width: 390, height: 838 });
  await button("Listen to A").click();
  await expect(dialog.locator("video:visible")).toHaveCount(1);
  expect(await dialog.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("solo.png") });
  await button("Change second video").click();
  await page.getByRole("button", { name: "Cancel", exact: true }).last().click();
  await expect(dialog.getByText("Lead with the garden.")).toBeVisible();
  await button("Change second video").click();
  await page.getByRole("button", { name: "Discard notes" }).click();
  await expect(dialog.getByRole("checkbox", { name: "Garden.webm" })).toBeVisible();
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});
