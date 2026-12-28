import { crc32, deflateRawSync } from "node:zlib";

// Classic ZIP entries, optionally with the signed descriptors used by streamed exports.
export function archive(
  rows: { name: string; body: string; store?: boolean; size?: number }[],
  streamed = true,
) {
  const records: Buffer[] = [];
  const directory: Buffer[] = [];
  let offset = 0;
  for (const { name, body, store, size } of rows) {
    const path = Buffer.from(name);
    const data = Buffer.from(body);
    const compressed = store ? data : deflateRawSync(data);
    const crc = crc32(data);
    const flags = streamed ? 0x0808 : 0x0800;
    const method = store ? 0 : 8;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(flags, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(path.length, 26);
    const descriptor = Buffer.alloc(16);
    descriptor.writeUInt32LE(0x08074b50, 0);
    descriptor.writeUInt32LE(crc, 4);
    descriptor.writeUInt32LE(compressed.length, 8);
    descriptor.writeUInt32LE(size ?? data.length, 12);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(flags, 8);
    central.writeUInt16LE(method, 10);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(compressed.length, 20);
    central.writeUInt32LE(size ?? data.length, 24);
    central.writeUInt16LE(path.length, 28);
    central.writeUInt32LE(offset, 42);
    if (!streamed) descriptor.copy(local, 14, 4);
    records.push(local, path, compressed);
    if (streamed) records.push(descriptor);
    directory.push(central, path);
    offset += local.length + path.length + compressed.length + (streamed ? descriptor.length : 0);
  }
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(rows.length, 8);
  end.writeUInt16LE(rows.length, 10);
  end.writeUInt32LE(Buffer.concat(directory).length, 12);
  end.writeUInt32LE(offset, 16);
  return Uint8Array.from(Buffer.concat([...records, ...directory, end]));
}
