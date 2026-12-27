/** Pictures made here for content tests, so nothing comes from outside. */
import { deflateSync } from "node:zlib";

type Call = (op: string, input?: unknown, ws?: string) => Promise<unknown>;

/** A plain picture made here, so nothing comes from outside: a soft gradient, as PNG. */
export function png(w = 320, h = 240, hue = 0): string {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (b: Buffer) => {
    let c = 0xffffffff;
    for (const x of b) c = crcTable[(c ^ x) & 0xff]! ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(td));
    return Buffer.concat([len, td, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head[8] = 8;
  head[9] = 2;
  const rows: Buffer[] = [];
  for (let y = 0; y < h; y++) {
    const row = Buffer.alloc(1 + w * 3);
    for (let x = 0; x < w; x++) {
      row[1 + x * 3] = (x * 255) / w + hue;
      row[2 + x * 3] = (y * 255) / h;
      row[3 + x * 3] = 160 - hue;
    }
    rows.push(row);
  }
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", head),
    chunk("IDAT", deflateSync(Buffer.concat(rows))),
    chunk("IEND", Buffer.alloc(0)),
  ]).toString("base64");
}

/** A picture in the library that the business owns and may use anywhere. */
export async function picture(call: Call, ws: string, name: string, hue = 0) {
  const out = (await call(
    "content.asset_import",
    {
      base64: png(320, 240, hue),
      name,
      rights: { licence: "owned", uses: ["social", "ads", "web", "print"] },
    },
    ws,
  )) as { asset: { id: string } };
  return out.asset.id;
}
