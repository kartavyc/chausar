import { t } from "@/i18n";
import { decodePicture } from "../agents/portrait-pixels";
import { invalidJpeg, validateJpeg } from "./skill-jpeg";
import { invalid as invalidPng, validatePng } from "./skill-png";

const limit = 200_000;
const invalidWebp = () =>
  new Error(t("Use a still WebP up to 200 KB and 1024 × 1024 pixels. Export without animation or metadata."));

// Only a single simple WebP frame. No extended container, animation, profiles,
// EXIF, unknown chunks or trailing bytes. RIFF pads odd chunks with a zero.
export function hasSimpleWebpHeader(bytes: Uint8Array<ArrayBuffer>) {
  if (bytes.length < 26) return false;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const size = view.getUint32(16, true);
  if (
    view.getUint32(0) !== 0x52494646 ||
    view.getUint32(4, true) !== bytes.length - 8 ||
    view.getUint32(8) !== 0x57454250 ||
    20 + size + (size & 1) !== bytes.length ||
    (size % 2 && bytes.at(-1) !== 0)
  )
    return false;
  switch (view.getUint32(12)) {
    case 0x5650384c: // VP8L signature and version
      return size > 5 && bytes[20] === 0x2f && !(bytes[24]! & 0xe0);
    case 0x56503820: // VP8 visible key frame and start code
      return size > 10 && (bytes[20]! & 0x11) === 0x10 && view.getUint16(23) === 0x9d01 && bytes[25] === 0x2a;
    default:
      return false;
  }
}

async function validateWebp(bytes: Uint8Array<ArrayBuffer>) {
  if (!hasSimpleWebpHeader(bytes)) throw invalidWebp();
  // Check dimensions before decoding and require the native decoder to read the pixels.
  const bitmap = await decodePicture(bytes.buffer, 1024);
  if (!bitmap) throw invalidWebp();
  const { width, height } = bitmap;
  bitmap.close();
  return { width, height, size: bytes.length };
}

function imageType(path: string) {
  if (/\.jpe?g$/i.test(path))
    return {
      format: "JPEG",
      prefix: "data:image/jpeg;base64,",
      validate: validateJpeg,
      invalid: invalidJpeg,
    };
  if (/\.png$/i.test(path))
    return { format: "PNG", prefix: "data:image/png;base64,", validate: validatePng, invalid: invalidPng };
  if (/\.webp$/i.test(path))
    return {
      format: "WebP",
      prefix: "data:image/webp;base64,",
      validate: validateWebp,
      invalid: invalidWebp,
    };
}

export const isSkillImage = (path: string) => !!imageType(path);

export function storedImageSize(path: string, size: number) {
  const type = imageType(path);
  if (!type) throw new Error();
  if (!size || size > limit) throw type.invalid();
  return type.prefix.length + 4 * Math.ceil(size / 3);
}

// A canonical data URL preserves the original bytes through JSON, revisions and rollback.
export async function readImage(file: Pick<File, "name" | "size" | "arrayBuffer">) {
  const type = imageType(file.name);
  if (!type) throw new Error();
  storedImageSize(file.name, file.size);
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    if (bytes.length !== file.size) throw type.invalid();
    await type.validate(bytes);
    let raw = "";
    for (let i = 0; i < bytes.length; i += 8192) raw += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return type.prefix + btoa(raw);
  } catch {
    throw type.invalid();
  }
}

// Other operations can supply stored files. Never point a preview at a URL,
// markup, a different format or unchecked bytes from a stored skill.
export async function inspectImage(path: string, text: string) {
  const type = imageType(path);
  if (!type) throw new Error();
  const { prefix, format, invalid, validate } = type;
  try {
    if (!text.startsWith(prefix) || text.length > storedImageSize(path, limit)) throw invalid();
    const raw = atob(text.slice(prefix.length));
    if (storedImageSize(path, raw.length) !== text.length || prefix + btoa(raw) !== text) throw invalid();
    return { format, ...(await validate(Uint8Array.from(raw, (c) => c.charCodeAt(0)))) };
  } catch {
    throw invalid();
  }
}
