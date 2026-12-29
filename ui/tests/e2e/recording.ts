import type { Page } from "@playwright/test";

/** A short, silent WebM recorded locally so the browser can decode a real frame. */
export async function recording(page: Page) {
  const data = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d")!;
    const stream = canvas.captureStream(15);
    const recorder = new MediaRecorder(stream, { mimeType: "video/webm;codecs=vp8" });
    const chunks: Blob[] = [];
    recorder.ondataavailable = (e) => chunks.push(e.data);
    const done = new Promise<void>((resolve) => (recorder.onstop = () => resolve()));
    recorder.start();
    for (let i = 0; i < 8; i++) {
      ctx.fillRect(i * 20, 0, 20, 100);
      await new Promise((resolve) => setTimeout(resolve, 80));
    }
    recorder.stop();
    await done;
    stream.getTracks().forEach((track) => track.stop());
    return Array.from(new Uint8Array(await new Blob(chunks).arrayBuffer()));
  });
  return Buffer.from(data).toString("base64");
}
