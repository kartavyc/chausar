/** A portrait is always a still square. The save sends only cropped pixels. */
import type { Thumbnail } from "@/contracts";

export const side = 96;
export const centre = { x: 50, y: 50, zoom: 100 };
export type Crop = typeof centre;
export const clamp = (v: number) => Math.max(0, Math.min(100, Math.round(v)));

function square() {
  const c = document.createElement("canvas");
  c.width = c.height = side;
  const ctx = c.getContext("2d");
  if (!ctx) throw new Error();
  return ctx;
}

const pairs = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, "0"));

export function saveCrop(bitmap: ImageBitmap, crop: Crop) {
  const ctx = square();
  drawCrop(ctx, bitmap, crop);
  const pixels = ctx.getImageData(0, 0, side, side).data;
  if (!pixels.some((v, i) => i % 4 === 3 && v)) return null;
  let text = "";
  for (const v of pixels) text += pairs[v];
  return text;
}

export function pictureUrl(text: string) {
  if (text.length !== side * side * 8 || /[^a-f0-9]/.test(text)) return null;
  const ctx = square();
  const pixels = ctx.createImageData(side, side);
  for (let i = 0; i < pixels.data.length; i++) pixels.data[i] = parseInt(text.slice(2 * i, 2 * i + 2), 16);
  ctx.putImageData(pixels, 0, 0);
  return ctx.canvas.toDataURL("image/png");
}

export function span(bitmap: ImageBitmap, zoom: number) {
  const size = (Math.min(bitmap.width, bitmap.height) * 100) / zoom;
  return { size, x: bitmap.width - size, y: bitmap.height - size };
}

export function drawCrop(ctx: CanvasRenderingContext2D, bitmap: ImageBitmap, crop: Crop) {
  const { size, x, y } = span(bitmap, crop.zoom);
  const edge = ctx.canvas.width;
  ctx.clearRect(0, 0, edge, edge);
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(bitmap, (crop.x * x) / 100, (crop.y * y) / 100, size, size, 0, 0, edge, edge);
}

// Limit the decoded size before asking the browser for a bitmap. Its own decoder
// still validates the file. A renamed SVG or HTML file never reaches an image tag.
function dimensions(raw: ArrayBuffer): [number, number] | null {
  const d = new DataView(raw);
  const at = (i: number) => d.getUint8(i);
  const word = (i: number) => d.getUint32(i);
  if (word(0) === 0x89504e47 && word(4) === 0x0d0a1a0a && word(12) === 0x49484452)
    return [word(16), word(20)];
  if (word(0) === 0x52494646 && word(8) === 0x57454250) {
    if (word(12) === 0x56503858)
      return [1 + (d.getUint32(23, true) >>> 8), 1 + (d.getUint32(26, true) >>> 8)];
    if (word(12) === 0x56503820) return [d.getUint16(26, true) & 0x3fff, d.getUint16(28, true) & 0x3fff];
    if (word(12) === 0x5650384c) {
      const bits = d.getUint32(21, true);
      return [1 + (bits & 0x3fff), 1 + ((bits >>> 14) & 0x3fff)];
    }
  }
  if (d.getUint16(0) === 0xffd8) {
    let i = 2;
    while (i < raw.byteLength && at(i) === 0xff) {
      while (at(i) === 0xff) i++;
      const marker = at(i++);
      if ([0xc0, 0xc1, 0xc2].includes(marker)) return [d.getUint16(i + 5), d.getUint16(i + 3)];
      if (marker === 0xda || marker === 0xd9 || d.getUint16(i) < 2) break;
      i += d.getUint16(i);
    }
  }
  return null;
}

// The local picker sends only a 96 × 96 crop. Keep the smaller limit for
// workspace files decoded by the engine and for inline previews.
export const localPictureLimit = 12 * 1024 * 1024;
export const portraitLimit = 512 * 1024;

export async function localPicture(file: File) {
  if (!file.size || file.size > localPictureLimit) return null;
  return decodePicture(await file.arrayBuffer(), 8192);
}

/** Content makes a small WebP from the stored asset. Treat the inline bytes
 * like a local file and check both lengths and picture bounds before decoding. */
export async function portraitPreview({ mime, base64 }: Thumbnail) {
  if (mime !== "image/webp" || !base64 || base64.length > Math.ceil(portraitLimit / 3) * 4) return null;
  try {
    const bytes = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
    if (bytes.length > portraitLimit) return null;
    const format = new DataView(bytes.buffer);
    if (format.getUint32(0) !== 0x52494646 || format.getUint32(8) !== 0x57454250) return null;
    return await decodePicture(bytes.buffer, 320);
  } catch {
    return null;
  }
}

export async function decodePicture(raw: ArrayBuffer, edge: number) {
  const dims = dimensions(raw);
  if (!dims || !within(...dims, edge)) return null;
  const bitmap = await createImageBitmap(new Blob([raw]), { imageOrientation: "from-image" });
  if (within(bitmap.width, bitmap.height, edge)) return bitmap;
  bitmap.close();
  return null;
}

function within(w: number, h: number, edge: number) {
  return w > 0 && h > 0 && w <= edge && h <= edge && w * h <= 24_000_000;
}
