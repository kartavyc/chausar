import { t } from "@/i18n";

// SkillFile.text is also what skills.read and skills.export return. A canonical
// data URL preserves the original bytes through JSON, revisions and rollback.
const prefix = "data:image/png;base64,";
const limit = 200_000;
export const isPng = (path: string) => /\.png$/i.test(path);
const invalid = () =>
  new Error(
    t(
      "Use a still, 8-bit grayscale or RGB PNG up to 200 KB and 1024 × 1024 pixels. Export without interlacing or extra metadata.",
    ),
  );

export function storedPngSize(size: number) {
  if (!size || size > limit) throw invalid();
  return prefix.length + 4 * Math.ceil(size / 3);
}

function crc32(bytes: Uint8Array) {
  let crc = -1;
  for (const byte of bytes) {
    crc ^= byte;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  return ~crc >>> 0;
}

// Only accept a single raster. No text, profiles, animation frames, unknown
// chunks or bytes after IEND. Check the dimensions before decompressing.
async function validate(bytes: Uint8Array<ArrayBuffer>) {
  const view = new DataView(bytes.buffer);
  const word = (at: number) => view.getUint32(at);
  if (bytes.length < 57 || word(0) !== 0x89504e47 || word(4) !== 0x0d0a1a0a) throw invalid();
  const width = word(16);
  const height = word(20);
  const channels = new Map([
    [0, 1],
    [2, 3],
    [4, 2],
    [6, 4],
  ]).get(bytes[25]!);
  if (
    !width ||
    width > 1024 ||
    !height ||
    height > 1024 ||
    !channels ||
    bytes[24] !== 8 ||
    bytes[26] ||
    bytes[27] ||
    bytes[28]
  )
    throw invalid();

  const headers = new Map([
    ["sRGB", 1],
    ["gAMA", 4],
    ["pHYs", 9],
    ["cHRM", 32],
  ]);
  const data: Uint8Array<ArrayBuffer>[] = [];
  for (let at = 8, count = 0; ; count++) {
    if (at + 12 > bytes.length || count >= 128) throw invalid();
    const size = word(at);
    const end = at + 8 + size;
    if (end + 4 > bytes.length || crc32(bytes.subarray(at + 4, end)) !== word(end)) throw invalid();
    const type = String.fromCharCode(...bytes.subarray(at + 4, at + 8));
    if (!count) {
      if (type !== "IHDR" || size !== 13) throw invalid();
    } else if (type === "IDAT") {
      data.push(bytes.subarray(at + 8, end));
    } else if (type === "IEND") {
      if (size || !data.length || end + 4 !== bytes.length) throw invalid();
      break;
    } else {
      if (data.length || headers.get(type) !== size) throw invalid();
      headers.delete(type);
    }
    at = end + 4;
  }

  // Bound inflated rows too. Feed small pieces so a compressed bomb cannot
  // force the decoder to expand the whole file before we can cancel it.
  const stride = 1 + width * channels;
  const compressed = new Blob(data);
  let offset = 0;
  const reader = new ReadableStream<Uint8Array<ArrayBuffer>>({
    async pull(controller) {
      if (offset >= compressed.size) return controller.close();
      controller.enqueue(new Uint8Array(await compressed.slice(offset, offset + 1024).arrayBuffer()));
      offset += 1024;
    },
  })
    .pipeThrough(new DecompressionStream("deflate"))
    .getReader();
  let read = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (read + value.length > height * stride) throw invalid();
      for (let i = (stride - (read % stride)) % stride; i < value.length; i += stride)
        if (value[i]! > 4) throw invalid();
      read += value.length;
    }
    if (read !== height * stride) throw invalid();
  } finally {
    await reader.cancel();
  }
  return { width, height, size: bytes.length };
}

export async function readPng(file: File) {
  storedPngSize(file.size);
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    if (bytes.length !== file.size) throw invalid();
    await validate(bytes);
    let raw = "";
    for (let i = 0; i < bytes.length; i += 8192) raw += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return prefix + btoa(raw);
  } catch {
    throw invalid();
  }
}

// Installed files may have been supplied through other operations. Never
// point the preview at a URL, markup or unchecked bytes from a stored skill.
export async function inspectPng(text: string) {
  try {
    if (!text.startsWith(prefix) || text.length > storedPngSize(limit)) throw invalid();
    const raw = atob(text.slice(prefix.length));
    if (storedPngSize(raw.length) !== text.length || prefix + btoa(raw) !== text) throw invalid();
    return await validate(Uint8Array.from(raw, (c) => c.charCodeAt(0)));
  } catch {
    throw invalid();
  }
}
