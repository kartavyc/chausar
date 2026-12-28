import { crc32, deflateRawSync } from "node:zlib";
import { expect, it, vi } from "vitest";
import { readSkill, skillFolders } from "@/features/market/skill-file";
import { skillZip } from "@/features/market/skill-zip";

const guide = "---\nname: Review\ndescription: Check an example.\n---\nRead [example](scripts/example.py).";
const source = "\uFEFF#!/usr/bin/env python3\r\n# उदाहरण\r\n";
type Entry = {
  name: string;
  text?: string;
  deflated?: boolean;
  size?: number;
  mode?: number;
  crc?: number;
  localName?: string;
  descriptor?: boolean;
  extra?: Buffer;
};

function zip(entries: Entry[]) {
  const locals: Buffer[] = [];
  const directory: Buffer[] = [];
  let offset = 0;
  for (const entry of entries) {
    const name = Buffer.from(entry.name);
    const localName = Buffer.from(entry.localName ?? entry.name);
    const data = Buffer.from(entry.text ?? "");
    const packed = entry.deflated ? deflateRawSync(data) : data;
    const size = entry.size ?? data.length;
    const crc = entry.crc ?? crc32(data);
    const flags = 0x800 | (entry.descriptor ? 8 : 0);
    const extra = entry.extra ?? Buffer.alloc(0);
    const header = Buffer.alloc(30);
    header.writeUInt32LE(0x04034b50);
    header.writeUInt16LE(20, 4);
    header.writeUInt16LE(flags, 6);
    header.writeUInt16LE(entry.deflated ? 8 : 0, 8);
    header.writeUInt16LE(localName.length, 26);
    header.writeUInt16LE(extra.length, 28);
    const descriptor = Buffer.alloc(entry.descriptor ? 16 : 0);
    if (entry.descriptor) {
      descriptor.writeUInt32LE(0x08074b50);
      descriptor.writeUInt32LE(crc, 4);
      descriptor.writeUInt32LE(packed.length, 8);
      descriptor.writeUInt32LE(size, 12);
    } else {
      header.writeUInt32LE(crc, 14);
      header.writeUInt32LE(packed.length, 18);
      header.writeUInt32LE(size, 22);
    }
    locals.push(header, localName, extra, packed, descriptor);
    const record = Buffer.alloc(46);
    record.writeUInt32LE(0x02014b50);
    record.writeUInt16LE(0x314, 4);
    header.copy(record, 6, 4, 14);
    record.writeUInt32LE(crc, 16);
    record.writeUInt32LE(packed.length, 20);
    record.writeUInt32LE(size, 24);
    record.writeUInt16LE(name.length, 28);
    record.writeUInt16LE(extra.length, 30);
    record.writeUInt16LE(entry.mode ?? (entry.name.endsWith("/") ? 0x41ed : 0x81a4), 40);
    record.writeUInt32LE(offset, 42);
    directory.push(record, name, extra);
    offset += header.length + localName.length + extra.length + packed.length + descriptor.length;
  }
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(
    directory.reduce((sum, part) => sum + part.length, 0),
    12,
  );
  end.writeUInt32LE(offset, 16);
  return new File([Uint8Array.from(Buffer.concat([...locals, ...directory, end]))], "skills.zip");
}

it("previews a root skill and a ZIP pack with the same resource checks as a folder", async () => {
  const files = await skillZip(
    zip([
      { name: "SKILL.md", text: guide },
      { name: "scripts/" },
      { name: "scripts/example.py", text: source, deflated: true, descriptor: true },
    ]),
  );
  expect(skillFolders(files)).toEqual([]);
  expect((await readSkill(files, { allowScripts: true })).files).toEqual([
    { path: "scripts/example.py", text: source },
  ]);

  const pack = await skillZip(
    zip([
      { name: "Pack/A/SKILL.md", text: guide },
      { name: "Pack/A/scripts/example.py", text: source },
      { name: "Pack/B/SKILL.md", text: guide },
      // A bad checksum in a sibling does not matter until that skill is chosen.
      { name: "Pack/B/scripts/example.py", text: "# Second source", crc: 0 },
    ]),
  );
  const [a, b] = skillFolders(pack);
  expect((await readSkill(a!.files, a)).files).toEqual([{ path: "scripts/example.py", text: source }]);
  await expect(readSkill(b!.files, b)).rejects.toThrow();
});

it("rejects traversal, duplicate names, link and special-file records, and alternate path metadata", async () => {
  const skill = { name: "A/SKILL.md", text: guide };
  for (const entry of [
    { name: "../../outside.py" },
    { name: "A/../outside.py" },
    { name: "/absolute.py" },
    { name: "C:\\outside.py" },
    { name: "a/skill.md" },
    { name: "A/scripts/link.py", mode: 0xa1ff, text: "../outside.py" },
    { name: "A/scripts/pipe.py", mode: 0x11a4 },
    { name: "A/scripts/example.py", localName: "B/scripts/example.py" },
    { name: "A/scripts/example.py", extra: Buffer.from([0x0d, 0x00, 0, 0]) },
  ]) {
    await expect(skillZip(zip([skill, entry]))).rejects.toThrow(/regular files/);
  }
  await expect(
    skillZip(zip([skill, { name: "A", text: "A file beside the apparent folder" }])),
  ).rejects.toThrow(/regular files/);
});

it("bounds ZIP size before reading and output during inflation", async () => {
  const tooLarge = { size: 16_000_001, arrayBuffer: vi.fn() };
  await expect(skillZip(tooLarge)).rejects.toThrow(/16 MB/);
  expect(tooLarge.arrayBuffer).not.toHaveBeenCalled();
  await expect(
    skillZip(zip([{ name: "SKILL.md", text: guide, deflated: true, size: 16_000_001 }])),
  ).rejects.toThrow(/16 MB/);
  const files = await skillZip(
    zip([
      { name: "SKILL.md", text: guide },
      { name: "scripts/example.py", text: source, deflated: true, size: 1 },
    ]),
  );
  await expect(readSkill(files, { allowScripts: true })).rejects.toThrow();
});
