import { t } from "@/i18n";
import { decodePicture } from "../agents/portrait-pixels";

export const invalidJpeg = () =>
  new Error(
    t("Use a baseline JPEG up to 200 KB and 1024 × 1024 pixels. Export without metadata or thumbnails."),
  );

// Browsers can recover a partial JPEG or ignore extra data after the last block.
// Walk a single baseline scan to its exact end before passing it to the decoder.
type Table = Map<number, number>;
type Component = { id: number; quantizer: number; blocks: number };
type Scan = { dc: Table; ac: Table; blocks: number };

function checkScan(data: Uint8Array, units: number, scan: Scan[]) {
  let at = 0;
  let byte = 0;
  let left = 0;
  function bit() {
    if (!left) {
      if (at >= data.length) throw invalidJpeg();
      byte = data[at++]!;
      if (byte === 255 && data[at++] !== 0) throw invalidJpeg();
      left = 8;
    }
    return (byte >> --left) & 1;
  }
  function symbol(table: Table) {
    // Leading 1 distinguishes codes of different lengths, including all-zero codes.
    let code = 1;
    for (let i = 0; i < 16; i++) {
      code = 2 * code + bit();
      const value = table.get(code);
      if (value !== undefined) return value;
    }
    throw invalidJpeg();
  }
  for (let i = 0; i < units; i++) {
    for (const { dc, ac, blocks } of scan) {
      for (let block = 0; block < blocks; block++) {
        for (let n = symbol(dc); n; n--) bit();
        for (let k = 1; k < 64;) {
          const value = symbol(ac);
          if (value === 0) break;
          k += 1 + (value >> 4);
          if (k > 64) throw invalidJpeg();
          for (let n = value & 15; n; n--) bit();
        }
      }
    }
  }
  if (at !== data.length) throw invalidJpeg();
  while (left) if (!bit()) throw invalidJpeg();
}

function readTables(data: Uint8Array, tables: Map<number, Table>) {
  for (let at = 0; at < data.length;) {
    const id = data[at++]!;
    if (![0, 1, 16, 17].includes(id) || tables.has(id) || at + 16 >= data.length) throw invalidJpeg();
    const counts = data.subarray(at, at + 16);
    at += 16;
    const table: Table = new Map();
    let code = 1;
    for (const [i, count] of counts.entries()) {
      code *= 2;
      // No all-ones code. Padding at the end must not decode to another symbol.
      if (code + count >= 2 ** (i + 2) || at + count > data.length) throw invalidJpeg();
      for (let n = 0; n < count; n++) {
        const value = data[at++]!;
        const size = value & 15;
        if (id < 16 ? value > 11 : size > 10 || (!size && value !== 0 && value !== 240)) throw invalidJpeg();
        table.set(code++, value);
      }
    }
    if (!table.size || table.size > (id < 16 ? 12 : 162)) throw invalidJpeg();
    tables.set(id, table);
  }
}

export async function validateJpeg(bytes: Uint8Array<ArrayBuffer>) {
  const d = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const end = bytes.length - 2;
  if (end < 8 || d.getUint16(0) !== 0xffd8 || d.getUint16(end) !== 0xffd9) throw invalidJpeg();
  const tables = new Map<number, Table>();
  const quantizers = new Set<number>();
  const components: Component[] = [];
  let width = 0;
  let height = 0;
  let units = 0;
  for (let at = 2; at + 4 <= end;) {
    const marker = d.getUint16(at);
    const next = at + 2 + d.getUint16(at + 2);
    if (next <= at + 4 || next > end) throw invalidJpeg();
    const data = bytes.subarray(at + 4, next);
    switch (marker) {
      case 0xffe0: // Only a fixed JFIF header with no embedded thumbnail.
        if (
          at !== 2 ||
          data.length !== 14 ||
          d.getUint32(at + 4) !== 0x4a464946 ||
          data[4] !== 0 ||
          data[5] !== 1 ||
          data[6]! > 2 ||
          data[7]! > 2 ||
          data[12] ||
          data[13]
        )
          throw invalidJpeg();
        break;
      case 0xffdb:
        if (data.length % 65) throw invalidJpeg();
        for (let i = 0; i < data.length; i += 65) {
          const id = data[i]!;
          if (id > 3 || quantizers.has(id) || data.subarray(i + 1, i + 65).includes(0)) throw invalidJpeg();
          quantizers.add(id);
        }
        break;
      case 0xffc4:
        readTables(data, tables);
        break;
      case 0xffc0: {
        const count = data[5]!;
        if (components.length || data[0] !== 8 || ![1, 3].includes(count) || data.length !== 6 + count * 3)
          throw invalidJpeg();
        height = d.getUint16(at + 5);
        width = d.getUint16(at + 7);
        if (!width || width > 1024 || !height || height > 1024) throw invalidJpeg();
        // Common grayscale, 4:4:4, 4:2:2 and 4:2:0 sampling.
        for (let i = 6; i < data.length; i += 3) {
          const id = data[i]!;
          const sampling = data[i + 1]!;
          if (
            components.some((c) => c.id === id) ||
            ![0x11, 0x21, 0x12, 0x22].includes(sampling) ||
            ((count === 1 || i !== 6) && sampling !== 0x11)
          )
            throw invalidJpeg();
          const h = sampling >> 4;
          const v = sampling & 15;
          if (i === 6) units = Math.ceil(width / (8 * h)) * Math.ceil(height / (8 * v));
          components.push({ id, quantizer: data[i + 2]!, blocks: h * v });
        }
        break;
      }
      case 0xffda: {
        if (
          !components.length ||
          data[0] !== components.length ||
          data.length !== 4 + 2 * components.length ||
          data.at(-3) !== 0 ||
          data.at(-2) !== 63 ||
          data.at(-1) !== 0
        )
          throw invalidJpeg();
        const scan = components.map(({ id, quantizer, blocks }, i) => {
          const selector = data[2 + 2 * i]!;
          const dc = tables.get(selector >> 4);
          const ac = tables.get(16 + (selector & 15));
          if (id !== data[1 + 2 * i] || !quantizers.has(quantizer) || !dc || !ac) throw invalidJpeg();
          return { dc, ac, blocks };
        });
        checkScan(bytes.subarray(next, end), units, scan);
        const bitmap = await decodePicture(bytes.buffer, 1024);
        if (!bitmap) throw invalidJpeg();
        const matches = bitmap.width === width && bitmap.height === height;
        bitmap.close();
        if (!matches) throw invalidJpeg();
        return { width, height, size: bytes.length };
      }
      default:
        throw invalidJpeg();
    }
    at = next;
  }
  throw invalidJpeg();
}
