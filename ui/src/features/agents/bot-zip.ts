import { t } from "@/i18n";
import { openBotLayout } from "./openbot";

export const maxBotFile = 16 * 1024 * 1024;
export const largeBotFile = () => new Error(t("Choose a bot export up to 16 MiB."));
const broken = () => new Error(t("This ZIP could not be read. Choose a ZIP of bot exports."));

type Entry = {
  name: string;
  start: number;
  finish: number;
  local: number;
  compressed: number;
  size: number;
  method: number;
  crc: number;
};

// Read only root JSON documents. Use central-directory sizes because streamed
// Rakazo exports put sizes and checksums after the compressed data.
function entries(bytes: Uint8Array<ArrayBuffer>) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const word = (offset: number) => view.getUint16(offset, true);
  const long = (offset: number) => view.getUint32(offset, true);
  let end = bytes.length - 22;
  for (; end >= Math.max(0, bytes.length - 22 - 65535); end--) {
    if (long(end) === 0x06054b50 && end + 22 + word(end + 20) === bytes.length) break;
  }
  if (end < Math.max(0, bytes.length - 22 - 65535)) throw broken();
  const count = word(end + 10);
  const offset = long(end + 16);
  if (
    word(end + 4) ||
    word(end + 6) ||
    word(end + 8) !== count ||
    count > 2048 ||
    offset + long(end + 12) !== end
  )
    throw broken();

  const decode = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  const directory = [];
  let at = offset;
  for (let i = 0; i < count; i++) {
    if (at + 46 > end || long(at) !== 0x02014b50) throw broken();
    const startName = at + 46;
    const endName = startName + word(at + 28);
    const next = endName + word(at + 30) + word(at + 32);
    if (next > end || word(at + 34)) throw broken();
    const path = bytes.subarray(startName, endName);
    const name = decode.decode(path);
    directory.push({ at, name, path });
    at = next;
  }
  if (at !== end) throw broken();

  // An OpenBot ZIP is a single export, even if some workspace files look
  // like bot setups. Check all its headers but inflate only the manifest.
  const layout = openBotLayout(directory.map(({ name }) => name));
  const names = new Set<string>();
  const found: Entry[] = [];
  let total = 0;
  for (const { at, name, path } of directory) {
    if (layout || (!name.startsWith(".") && /^[^/\\:\p{Cc}]+\.json$/iu.test(name))) {
      const folder = name.endsWith("/");
      const key = name.replace(/\/$/, "").normalize("NFC").toLowerCase();
      const unixType = (long(at + 38) >>> 16) & 0xf000;
      const flags = word(at + 8);
      const method = word(at + 10);
      const crc = long(at + 16);
      const compressed = long(at + 20);
      const size = long(at + 24);
      const local = long(at + 42);
      if (
        names.has(key) ||
        (unixType && unixType !== (folder ? 0x4000 : 0x8000)) ||
        (folder && size !== 0) ||
        flags & ~0x080e ||
        (method !== 0 && method !== 8) ||
        (method === 0 && compressed !== size) ||
        local + 30 > offset ||
        long(local) !== 0x04034b50 ||
        word(local + 6) !== flags ||
        word(local + 8) !== method ||
        word(local + 26) !== path.length
      )
        throw broken();
      const start = local + 30 + path.length + word(local + 28);
      const stop = start + compressed;
      if (stop > offset || !path.every((byte, j) => byte === bytes[local + 30 + j])) throw broken();
      const matches = (at: number) =>
        at + 12 <= offset && long(at) === crc && long(at + 4) === compressed && long(at + 8) === size;
      let finish = stop;
      if (flags & 8) {
        if (stop + 16 <= offset && long(stop) === 0x08074b50 && matches(stop + 4)) finish += 16;
        else if (matches(stop)) finish += 12;
        else throw broken();
      } else if (!matches(local + 14)) throw broken();
      if (!layout || name === layout.manifest) total += size;
      if (total > maxBotFile) throw largeBotFile();
      names.add(key);
      found.push({ name, start, finish, local, compressed, size, method, crc });
    }
  }
  if (!found.length) throw broken();
  const sorted = found.toSorted((a, b) => a.local - b.local);
  if (sorted.some((entry, i) => i > 0 && entry.local < sorted[i - 1]!.finish)) throw broken();
  return {
    files: layout ? found.filter((row) => row.name === layout.manifest) : found,
    paths: layout?.paths,
  };
}

function checksum(bytes: Uint8Array) {
  let crc = -1;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  return ~crc >>> 0;
}

async function unpack(data: Uint8Array<ArrayBuffer>, row: Entry) {
  if (row.method === 0) return data;
  const result = new Uint8Array(row.size);
  let sent = 0;
  const reader = new ReadableStream<Uint8Array<ArrayBuffer>>({
    pull(controller) {
      if (sent === data.length) return controller.close();
      const chunk = data.subarray(sent, sent + 1024);
      sent += chunk.length;
      controller.enqueue(chunk);
    },
  })
    .pipeThrough(new DecompressionStream("deflate-raw"))
    .getReader();
  let read = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (read + value.length > row.size) throw broken();
      result.set(value, read);
      read += value.length;
    }
    if (read !== row.size) throw broken();
    return result;
  } finally {
    await reader.cancel().catch(() => {});
  }
}

export async function* readBotZip(buffer: ArrayBuffer) {
  if (buffer.byteLength > maxBotFile) throw largeBotFile();
  const bytes = new Uint8Array(buffer);
  let archive: ReturnType<typeof entries>;
  try {
    archive = entries(bytes);
  } catch (error) {
    if (error instanceof TypeError) throw broken();
    throw error;
  }
  const decode = new TextDecoder("utf-8", { fatal: true });
  for (const row of archive.files) {
    let text: string;
    try {
      const data = await unpack(bytes.subarray(row.start, row.start + row.compressed), row);
      if (checksum(data) !== row.crc) throw broken();
      text = decode.decode(data);
    } catch {
      throw broken();
    }
    yield { name: row.name, text, paths: archive.paths };
  }
}

// Stored entries are enough for a few text profiles. Names carry the UTF-8 flag
// so Hindi names survive, and the date is the earliest a ZIP can hold.
export function writeBotZip(files: { name: string; text: string }[]) {
  const encode = new TextEncoder();
  const records: Uint8Array[] = [];
  const directory: Uint8Array[] = [];
  let offset = 0;
  for (const file of files) {
    const name = encode.encode(file.name);
    const data = encode.encode(file.text);
    const local = new DataView(new ArrayBuffer(30));
    const central = new DataView(new ArrayBuffer(46));
    local.setUint32(0, 0x04034b50, true);
    central.setUint32(0, 0x02014b50, true);
    central.setUint16(4, 20, true);
    central.setUint32(42, offset, true);
    // The same fields follow each signature, two bytes later in the directory.
    for (const [view, at] of [
      [local, 4],
      [central, 6],
    ] as const) {
      view.setUint16(at, 20, true);
      view.setUint16(at + 2, 0x0800, true);
      view.setUint16(at + 8, 0x21, true);
      view.setUint32(at + 10, checksum(data), true);
      view.setUint32(at + 14, data.length, true);
      view.setUint32(at + 18, data.length, true);
      view.setUint16(at + 22, name.length, true);
    }
    records.push(new Uint8Array(local.buffer), name, data);
    directory.push(new Uint8Array(central.buffer), name);
    offset += 30 + name.length + data.length;
  }
  const size = directory.reduce((sum, part) => sum + part.length, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054b50, true);
  end.setUint16(8, files.length, true);
  end.setUint16(10, files.length, true);
  end.setUint32(12, size, true);
  end.setUint32(16, offset, true);
  const zip = new Uint8Array(offset + size + 22);
  let at = 0;
  for (const part of [...records, ...directory, new Uint8Array(end.buffer)]) {
    zip.set(part, at);
    at += part.length;
  }
  return zip;
}
