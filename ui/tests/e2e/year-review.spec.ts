import { DatabaseSync } from "node:sqlite";
import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

async function seedReviewWorkspace(app: Stage, name: string) {
  const ws = await app.workspace(name);
  const task = (await app.call("tasks.create", { title: "Private job" }, ws)) as { id: string };
  await app.call("tasks.update", { id: task.id, event: "finish" }, ws);
  const y = (await app.call("conversations.year", {}, ws)) as { year: number };
  const chat = (await app.call("conversations.create", {}, ws)) as { id: string };
  // Seed a complete past year to exercise the graph even on New Year's Day.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    // The engine can be finishing the previous task in its own connection.
    db.exec("PRAGMA busy_timeout=5000; BEGIN IMMEDIATE");
    const add = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'owner','complete','Private job',?,?)",
    );
    for (let month = 0; month < 12; month++) {
      const at = Date.UTC(y.year - 1, month, 15);
      for (let n = 0; n <= month; n++) add.run(ws + "_" + month + "_" + n, ws, chat.id, at, at);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return { ws, year: y.year };
}

function assertContainerHeader(bytes: Buffer, filename: string) {
  expect(bytes.length).toBeGreaterThan(1024);
  if (filename.endsWith(".webm")) {
    expect([...bytes.subarray(0, 4)]).toEqual([0x1a, 0x45, 0xdf, 0xa3]);
    return "video/webm";
  }
  expect(filename.endsWith(".mp4")).toBe(true);
  expect(bytes.subarray(4, 8).toString("ascii")).toBe("ftyp");
  return "video/mp4";
}

/** Loads the downloaded video bytes into a fresh <video> in Chromium to verify real decodability. */
async function decodeVideoInBrowser(page: Page, bytes: Buffer, mimeType: string) {
  return page.evaluate(
    async ({ b64, type }) => {
      const raw = Uint8Array.from(atob(b64), (ch) => ch.charCodeAt(0));
      const url = URL.createObjectURL(new Blob([raw], { type }));
      const video = document.createElement("video");
      video.muted = true;
      video.playsInline = true;
      video.preload = "auto";
      try {
        await new Promise<void>((resolve, reject) => {
          const timer = setTimeout(() => reject(new Error("Timed out decoding exported video")), 10_000);
          const settle = (fn: () => void) => {
            clearTimeout(timer);
            fn();
          };
          video.addEventListener("loadeddata", () => settle(resolve), { once: true });
          video.addEventListener(
            "error",
            () => settle(() => reject(new Error(video.error?.message || "Video decode failed"))),
            { once: true },
          );
          video.src = url;
          video.load();
        });
        const canvas = document.createElement("canvas");
        canvas.width = video.videoWidth;
        canvas.height = video.videoHeight;
        const ctx = canvas.getContext("2d");
        if (!ctx) throw new Error("2D context unavailable for decode verification");
        ctx.drawImage(video, 0, 0);
        const pixel = Array.from(ctx.getImageData(20, 20, 1, 1).data);
        await video.play();
        await new Promise<void>((resolve) => {
          const timer = setTimeout(resolve, 2_000);
          const check = () => {
            if (video.currentTime >= 0.2 || video.ended) {
              clearTimeout(timer);
              video.removeEventListener("timeupdate", check);
              video.removeEventListener("ended", check);
              resolve();
            }
          };
          video.addEventListener("timeupdate", check);
          video.addEventListener("ended", check);
          check();
        });
        const audioBytes =
          (video as HTMLVideoElement & { webkitAudioDecodedByteCount?: number })
            .webkitAudioDecodedByteCount ?? 0;
        return {
          width: video.videoWidth,
          height: video.videoHeight,
          readyState: video.readyState,
          currentTime: video.currentTime,
          ended: video.ended,
          pixel,
          audioBytes,
        };
      } finally {
        video.pause();
        video.removeAttribute("src");
        video.load();
        URL.revokeObjectURL(url);
      }
    },
    { b64: bytes.toString("base64"), type: mimeType },
  );
}

test("review is annual, uses real activity and exports exactly the chosen anonymous card", async ({
  page,
  app,
}, info) => {
  const { ws, year } = await seedReviewWorkspace(app, "Secret Studio");
  await app.open(page, "/dashboards", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Year in review").click();
  await button("Rhythm").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByText("Agents replying")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("heading", { name: "Tasks completed" })).toBeVisible();
  await page.screenshot({ animations: "disabled", path: info.outputPath("activity.png") });
  await button("Share card").click();
  const canvas = page.getByRole("dialog").locator("canvas");
  await expect(canvas).toHaveAccessibleName(/Tasks completed · 1/);
  await expect(canvas).not.toHaveAccessibleName(/Secret Studio|Private job/);
  const image = () => canvas.evaluate((e) => (e as HTMLCanvasElement).toDataURL());
  const anonymous = await image();
  const check = page.getByRole("checkbox", { name: "Include workspace name" });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ animations: "disabled", path: info.outputPath("phone.png") });
  await check.click();
  await expect(canvas).toHaveAccessibleName(/Secret Studio/);
  await expect.poll(image).not.toEqual(anonymous);
  await check.click();
  await expect.poll(image).toEqual(anonymous);
  const download = page.waitForEvent("download");
  await button("Download PNG").click();
  const bytes = await readFile(await (await download).path());
  expect(bytes.readUInt32BE(16)).toBe(1200);
  expect(bytes.readUInt32BE(20)).toBe(660);
  expect(bytes.toString("base64")).toBe(anonymous.split(",")[1]);
  await page.getByRole("combobox", { name: "Review year" }).click();
  await page.getByRole("option", { name: String(year - 1) }).click();
  await expect(page.getByText("78", { exact: true })).toBeVisible();
  await expect(page.getByText("December · 12", { exact: true })).toHaveCount(1);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.screenshot({ animations: "disabled", path: info.outputPath("year.png") });
  await page.getByRole("combobox", { name: "Review year" }).click();
  await page.getByRole("option", { name: String(year - 2) }).click();
  await expect(page.getByText("No saved activity for this year. Try another year.")).toBeVisible();
  await expect(canvas).toHaveCount(0);
});

test("exports an offline silent animated video with private preview, cancellation and decodable output", async ({
  page,
  app,
}) => {
  const { ws, year } = await seedReviewWorkspace(app, "Quiet Atelier");
  await app.open(page, "/dashboards", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Year in review").click();
  await page.getByRole("combobox", { name: "Review year" }).click();
  await page.getByRole("option", { name: String(year - 1) }).click();
  await expect(page.getByText("78", { exact: true })).toBeVisible();
  await button("Share card").click();

  // Safe cancellation mid-recording preserves static fallback without downloading.
  let downloadsSeen = 0;
  page.on("download", () => {
    downloadsSeen += 1;
  });
  await button("Make video").click();
  await expect(page.getByRole("progressbar", { name: "Video export progress" })).toBeVisible();
  await button("Cancel").click();
  await expect(
    page.getByText("Video creation cancelled. The PNG image and text summary are still available."),
  ).toBeVisible();
  await expect(page.getByRole("dialog").locator("video")).toHaveCount(0);
  await expect(button("Download PNG")).toBeVisible();
  expect(downloadsSeen).toBe(0);

  // Full offline export builds a private preview first, without automatic download.
  await button("Make video").click();
  await expect(button("Download video")).toBeVisible({ timeout: 15_000 });
  expect(downloadsSeen).toBe(0);

  const preview = page.getByRole("dialog").locator("video");
  await expect(preview).toBeVisible();
  await expect(preview).toHaveAccessibleName(new RegExp(`Animated year in review video for ${year - 1}`));
  await expect(preview).not.toHaveAccessibleName(/Quiet Atelier|Private job/);
  const previewProps = await preview.evaluate((node) => {
    const el = node as HTMLVideoElement;
    return { muted: el.muted, controls: el.controls, src: el.currentSrc || el.src };
  });
  expect(previewProps.muted).toBe(true);
  expect(previewProps.controls).toBe(true);
  expect(previewProps.src.startsWith("blob:")).toBe(true);

  // Explicit download produces a real decodable, silent Chausar video file.
  const downloadEvent = page.waitForEvent("download");
  await button("Download video").click();
  const download = await downloadEvent;
  const filename = download.suggestedFilename();
  expect(filename).toMatch(new RegExp(`^chausar-${year - 1}\\.(webm|mp4)$`));
  const filePath = await download.path();
  expect(filePath).toBeTruthy();
  const bytes = await readFile(filePath!);
  const mimeType = assertContainerHeader(bytes, filename);
  const decoded = await decodeVideoInBrowser(page, bytes, mimeType);
  expect(decoded.width).toBe(1200);
  expect(decoded.height).toBe(660);
  expect(decoded.readyState).toBeGreaterThanOrEqual(2);
  expect(decoded.currentTime > 0 || decoded.ended).toBe(true);
  expect(decoded.audioBytes).toBe(0);
  // Top-left margin pixel should decode to Chausar's deep-emerald #10352e backdrop.
  const [r = 255, g = 0, , a = 0] = decoded.pixel;
  expect(a).toBe(255);
  expect(g).toBeGreaterThan(r);
  expect(g).toBeGreaterThanOrEqual(25);
  expect(g).toBeLessThanOrEqual(95);

  // Changing privacy choice clears the old preview so stale content cannot be downloaded.
  await page.getByRole("checkbox", { name: "Include workspace name" }).click();
  await expect(preview).toHaveCount(0);
  await expect(button("Make video")).toBeVisible();
});

test("exports a decodable animated year review video in Hindi", async ({ page, app }) => {
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const { ws, year } = await seedReviewWorkspace(app, "गुप्त स्टूडियो");
  await app.open(page, "/dashboards", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("साल की झलक").click();
  await button("कार्ड साझा करें").click();

  await button("वीडियो बनाएँ").click();
  await expect(button("वीडियो डाउनलोड करें")).toBeVisible({ timeout: 15_000 });
  const preview = page.getByRole("dialog").locator("video");
  await expect(preview).toHaveAccessibleName(new RegExp(`${year} का एनिमेटेड साल की झलक वीडियो`));
  await expect(preview).not.toHaveAccessibleName(/गुप्त स्टूडियो|Private job/);

  const downloadEvent = page.waitForEvent("download");
  await button("वीडियो डाउनलोड करें").click();
  const download = await downloadEvent;
  const filename = download.suggestedFilename();
  expect(filename).toMatch(new RegExp(`^chausar-${year}\\.(webm|mp4)$`));
  const bytes = await readFile((await download.path())!);
  const mimeType = assertContainerHeader(bytes, filename);
  const decoded = await decodeVideoInBrowser(page, bytes, mimeType);
  expect(decoded.width).toBe(1200);
  expect(decoded.height).toBe(660);
  expect(decoded.currentTime > 0 || decoded.ended).toBe(true);
  expect(decoded.audioBytes).toBe(0);
});

test("preserves accessible static fallback when video export is unsupported", async ({ page, app }) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, "MediaRecorder", { value: undefined, configurable: true });
  });
  const { ws } = await seedReviewWorkspace(app, "Fallback Studio");
  await app.open(page, "/dashboards", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Year in review").click();
  await button("Share card").click();

  await expect(button("Make video")).toHaveCount(0);
  await expect(
    page.getByText(
      "Animated video export is not available in this browser. Download the PNG image or copy the text summary instead.",
    ),
  ).toBeVisible();
  await expect(page.getByRole("dialog").locator("canvas")).toBeVisible();
  const downloadEvent = page.waitForEvent("download");
  await button("Download PNG").click();
  const bytes = await readFile((await (await downloadEvent).path())!);
  expect(bytes.readUInt32BE(16)).toBe(1200);
  expect(bytes.readUInt32BE(20)).toBe(660);
});
