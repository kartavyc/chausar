export function crc32(bytes: Uint8Array) {
  let crc = -1;
  for (const byte of bytes) {
    crc ^= byte;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  return ~crc >>> 0;
}

type ZipEntry = Pick<File, "name" | "size" | "type" | "webkitRelativePath" | "arrayBuffer">;

// Check the directory and all ranges up front. Inflate and verify only entries the reader needs.
export async function readZip(
  file: Pick<File, "size" | "arrayBuffer">,
  {
    limit,
    maxFiles,
    validPath,
    invalid,
    tooLarge,
    office,
  }: {
    limit: number;
    maxFiles: number;
    validPath: (path: string) => boolean;
    invalid: () => Error;
    tooLarge: () => Error;
    office?: boolean;
  },
): Promise<ZipEntry[]> {
  if (file.size > limit) throw tooLarge();
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (bytes.length !== file.size) throw invalid();
  const view = new DataView(bytes.buffer);
  const word = (at: number) => view.getUint16(at, true);
  const long = (at: number) => view.getUint32(at, true);
  const lowest = Math.max(0, bytes.length - 22 - 65535);
  let end = bytes.length - 22;
  while (end >= lowest && (long(end) !== 0x06054b50 || end + 22 + word(end + 20) !== bytes.length)) end--;
  if (end < lowest) throw invalid();

  const count = word(end + 10);
  const central = long(end + 16);
  if (
    word(end + 4) ||
    word(end + 6) ||
    word(end + 8) !== count ||
    !count ||
    count > maxFiles ||
    central + long(end + 12) !== end
  )
    throw invalid();

  const decode = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  const names = new Map<string, boolean>();
  const files: ZipEntry[] = [];
  const ranges: { start: number; end: number }[] = [];
  let total = 0;

  function extra(from: number, to: number) {
    // The extra records can carry link targets or alternate paths. Accept timestamps, UID/GID and optional Office padding.
    while (from < to) {
      if (
        from + 4 > to ||
        (![0x5455, 0x000a, 0x7875].includes(word(from)) && !(office && word(from) === 0xa220))
      )
        throw invalid();
      from += 4 + word(from + 2);
    }
    if (from !== to) throw invalid();
  }

  let at = central;
  for (let i = 0; i < count; i++) {
    if (at + 46 > end || long(at) !== 0x02014b50 || word(at + 34)) throw invalid();
    const nameEnd = at + 46 + word(at + 28);
    const extraEnd = nameEnd + word(at + 30);
    const next = extraEnd + word(at + 32);
    if (next > end) throw invalid();
    const rawName = bytes.subarray(at + 46, nameEnd);
    let name;
    try {
      name = decode.decode(rawName);
    } catch {
      throw invalid();
    }
    const directory = name.endsWith("/");
    const path = directory ? name.slice(0, -1) : name;
    const key = path.normalize("NFC").toLowerCase();
    const attributes = long(at + 38);
    const kind = (attributes >>> 16) & 0xf000;
    const flags = word(at + 8);
    const method = word(at + 10);
    const crc = long(at + 16);
    const packed = long(at + 20);
    const size = long(at + 24);
    const local = long(at + 42);
    if (
      !validPath(path) ||
      path.length > 312 ||
      path.split("/").length > 9 ||
      names.has(key) ||
      (kind && kind !== (directory ? 0x4000 : 0x8000)) ||
      (!directory && (attributes & 0x10) !== 0) ||
      (attributes & 0x400) !== 0 ||
      (directory && size !== 0) ||
      flags & ~0x080e ||
      (method !== 0 && method !== 8) ||
      (method === 0 && packed !== size) ||
      local + 30 > central ||
      long(local) !== 0x04034b50 ||
      word(local + 6) !== flags ||
      word(local + 8) !== method ||
      word(local + 26) !== rawName.length
    )
      throw invalid();
    const localName = local + 30;
    const start = localName + rawName.length + word(local + 28);
    const stop = start + packed;
    if (stop > central || !rawName.every((byte, j) => byte === bytes[localName + j])) throw invalid();
    extra(nameEnd, extraEnd);
    extra(localName + rawName.length, start);
    const matches = (p: number) =>
      p + 12 <= central && long(p) === crc && long(p + 4) === packed && long(p + 8) === size;
    let finish = stop;
    if (flags & 8) {
      if ((long(local + 14) || long(local + 18) || long(local + 22)) && !matches(local + 14)) throw invalid();
      if (stop + 16 <= central && long(stop) === 0x08074b50 && matches(stop + 4)) finish += 16;
      else if (matches(stop)) finish += 12;
      else throw invalid();
    } else if (!matches(local + 14)) throw invalid();
    ranges.push({ start: local, end: finish });

    total += size;
    if (total > limit) throw tooLarge();
    names.set(key, directory);
    if (!directory) {
      files.push({
        name: path.split("/").at(-1)!,
        webkitRelativePath: "archive/" + path,
        type: "",
        size,
        arrayBuffer: () => unpack(bytes.subarray(start, stop), method, size, crc, invalid),
      });
    }
    at = next;
  }

  ranges.sort((a, b) => a.start - b.start);
  if (
    at !== end ||
    !files.length ||
    ranges.some((range, i) => range.start !== (ranges[i - 1]?.end ?? 0)) ||
    ranges.at(-1)?.end !== central
  )
    throw invalid();
  for (const path of names.keys()) {
    const parts = path.split("/");
    while (parts.pop() && parts.length) if (names.get(parts.join("/")) === false) throw invalid();
  }
  return files;
}

async function unpack(
  data: Uint8Array<ArrayBuffer>,
  method: number,
  size: number,
  expectedCrc: number,
  invalid: () => Error,
) {
  let result = data;
  try {
    if (method === 8) {
      result = new Uint8Array(size);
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
          if (read + value.length > size) throw invalid();
          result.set(value, read);
          read += value.length;
        }
        if (read !== size) throw invalid();
      } finally {
        await reader.cancel().catch(() => {});
      }
    }
    if (crc32(result) !== expectedCrc) throw invalid();
    return result.slice().buffer;
  } catch {
    throw invalid();
  }
}
