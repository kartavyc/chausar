import { crc32, deflateSync } from "node:zlib";
import { expect, it, vi } from "vitest";
import { readSkill, skillFolders } from "@/features/market/skill-file";
import { packSaveInput, readPack } from "@/features/market/skill-pack";
import { inspectImage, hasSimpleWebpHeader, storedImageSize } from "@/features/market/skill-image";
import { compareFiles, needsImageReview } from "@/features/market/skill-revision";

const document = "---\nname: Proof\ndescription: Review a proof.\n---\nCheck the colors.";
const local = (path: string, content: BlobPart, type = "") => {
  const file = new File([content], path.split("/").at(-1)!, { type });
  Object.defineProperty(file, "webkitRelativePath", { value: path.includes("/") ? path : "" });
  return file;
};
const main = local("Proof/SKILL.md", document);
const word = (n: number) => {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32BE(n);
  return bytes;
};
function chunk(tag: string, bytes: Buffer) {
  const data = Buffer.concat([Buffer.from(tag), bytes]);
  return Buffer.concat([word(bytes.length), data, word(crc32(data))]);
}
function png({
  width = 1,
  row = [0, 239, 44, 0],
  extra = Buffer.alloc(0),
  compressed = deflateSync(Buffer.from(row)),
} = {}) {
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    chunk("IHDR", Buffer.concat([word(width), word(1), Buffer.from([8, 2, 0, 0, 0])])),
    extra,
    chunk("IDAT", compressed),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
const data = (bytes: Buffer) => "data:image/png;base64," + bytes.toString("base64");

it("keeps exact PNG bytes through save input, JSON storage and a document-only repair", async () => {
  const bytes = png();
  const path = "assets/icon.png";
  const plan = await readSkill([main, local("Proof/" + path, bytes)]);
  const rows = compareFiles(undefined, plan);
  expect(needsImageReview(rows)).toBe(true);
  expect(needsImageReview([{ ...rows[0]!, old: data(bytes) }])).toBe(false);
  expect(needsImageReview([{ ...rows[0]!, old: data(png({ row: [0, 255, 177, 0] })) }])).toBe(true);
  const input = packSaveInput(plan.name, plan, { kind: "install" });
  expect(input.files).toEqual([{ path, text: data(bytes) }]);
  const keep = JSON.parse(JSON.stringify(input.files));
  const repaired = await readSkill([local("SKILL.md", document + "\n![icon](assets/icon.png)")], { keep });
  expect(repaired.files).toEqual(plan.files);
  expect(await inspectImage(path, repaired.files[0]!.text)).toEqual({
    format: "PNG",
    size: bytes.length,
    width: 1,
    height: 1,
  });
});

it("copies only linked shared images, without reading siblings or losing valid pack entries", async () => {
  const image = local("Kit/shared/Icon.PNG", png());
  const spare = local("Kit/shared/spare.png", "wrong");
  const unused = vi.spyOn(spare, "arrayBuffer");
  const read = vi.spyOn(image, "arrayBuffer");
  const entries = await readPack(
    skillFolders([
      local("Kit/A/SKILL.md", document + "\n![mark](../shared/Icon.PNG)"),
      local("Kit/B/SKILL.md", document + "\nRead ../shared/guide.md"),
      local("Kit/shared/guide.md", "![icon](Icon.PNG)"),
      local("Kit/C/SKILL.md", document + "\nRead ../shared/bad.png"),
      local("Kit/shared/bad.png", "not an image"),
      image,
      spare,
    ]),
  );
  const file = { path: "shared/Icon.PNG", text: data(png()) };
  expect(entries).toMatchObject([
    { folder: "A", plan: { files: [file] } },
    { folder: "B", plan: { files: [{ path: "shared/guide.md" }, file] } },
    { folder: "C", error: expect.stringMatching(/PNG/) },
  ]);
  expect(read).toHaveBeenCalledTimes(1);
  expect(unused).not.toHaveBeenCalled();
});

it("rejects spoofed, damaged, active, oversized or unbounded images even with a PNG MIME type", async () => {
  const corrupt = png();
  corrupt[29] = corrupt[29]! ^ 1;
  for (const content of [
    "<svg onload='alert(1)'/>",
    "#!/bin/sh",
    corrupt,
    png().subarray(0, -1),
    Buffer.concat([png(), Buffer.from("extra")]),
    png({ width: 0 }),
    png({ width: 1025, row: Array(3076).fill(0) }),
    png({ row: [0, 1, 2] }),
    png({ row: [5, 1, 2, 3] }),
    png({ compressed: Buffer.from("damaged") }),
    png({ compressed: deflateSync(Buffer.alloc(500000)) }),
    png({ extra: chunk("tEXt", Buffer.from("notes\0private")) }),
    png({ extra: chunk("acTL", Buffer.alloc(8)) }),
  ])
    await expect(readSkill([main, local("Proof/icon.png", content, "image/png")])).rejects.toThrow(/PNG/);
});

it("bounds storage including base64 overhead before reading and rejects alias and escape paths", async () => {
  const first = vi.spyOn(main, "arrayBuffer");
  await expect(readSkill([main, local("Proof/large.png", new Uint8Array(200001))])).rejects.toThrow(/PNG/);
  const files = Array.from({ length: 4 }, (_, i) => local("Proof/" + i + ".png", new Uint8Array(190000)));
  await expect(readSkill([main, ...files])).rejects.toThrow(/1 MB/);
  expect(first).not.toHaveBeenCalled();
  for (const f of [
    local("Proof/../icon.png", png()),
    local("Proof/scripts/icon.png", png()),
    local("Proof/icon.png", png(), "inode/symlink"),
    local("Proof/icon.png.js", png()),
  ])
    await expect(readSkill([main, f])).rejects.toThrow();
  for (const file of [
    { path: "icon.png", text: "https://example.invalid/picture.png" },
    { path: "icon.png", text: data(Buffer.from("<svg/>")) },
    { path: "icon.png", text: data(png()) + "\n" },
    { path: "../icon.png", text: data(png()) },
    { path: "scripts/start.sh", text: "echo unsafe" },
  ])
    await expect(readSkill([local("SKILL.md", document)], { keep: [file] })).rejects.toThrow();
});

const webp = "UklGRhgAAABXRUJQVlA4TAwAAAAvAAAAAChHPwvV/wA=";
const proof = "shared/Proof.WebP";
const webpData = "data:image/webp;base64," + webp;

it("checks the WebP container before handing a single frame to the image decoder", async () => {
  const bytes = Buffer.from(webp, "base64");
  expect(hasSimpleWebpHeader(bytes)).toBe(true);
  const extra = Buffer.concat([bytes, Buffer.from("EXIF\0\0\0\0")]);
  extra.writeUInt32LE(extra.length - 8, 4);
  const extended = Buffer.from(bytes);
  extended.write("VP8X", 12);
  const padding = Buffer.from(bytes);
  padding.writeUInt32LE(11, 16);
  padding[31] = 1;
  for (const bad of [
    extended,
    extra,
    padding,
    png(),
    bytes.subarray(0, -1),
    Buffer.from("<svg onload='alert(1)'/>"),
  ]) {
    expect(hasSimpleWebpHeader(bad)).toBe(false);
    await expect(readSkill([main, local("Proof/" + proof, bad, "image/webp")])).rejects.toThrow(/WebP/);
  }
  const tooWide = Buffer.from(bytes);
  tooWide.writeUInt32LE(1024, 21); // VP8L stores width minus one.
  await expect(readSkill([main, local("Proof/" + proof, tooWide)])).rejects.toThrow(/WebP/);
  for (const text of [data(png()), webpData + "\n", "https://example.invalid/proof.webp"])
    await expect(readSkill([local("SKILL.md", document)], { keep: [{ path: proof, text }] })).rejects.toThrow(
      /WebP/,
    );
  await expect(inspectImage("icon.png", webpData)).rejects.toThrow(/PNG/);
});

it("charges WebP storage before reading and requires review for changed bytes only", async () => {
  expect(storedImageSize(proof, 32)).toBe(webpData.length);
  const large = local("Proof/" + proof, new Uint8Array(200001));
  const read = vi.spyOn(large, "arrayBuffer");
  await expect(readSkill([main, large])).rejects.toThrow(/WebP/);
  expect(read).not.toHaveBeenCalled();
  const files = Array.from({ length: 4 }, (_, i) => local("Proof/" + i + ".webp", new Uint8Array(190000)));
  await expect(readSkill([main, ...files])).rejects.toThrow(/1 MB/);
  const row = { path: proof, old: undefined, next: webpData, state: "Added" };
  expect(needsImageReview([row])).toBe(true);
  expect(needsImageReview([{ ...row, old: webpData }])).toBe(false);
  expect(
    needsImageReview([
      { ...row, old: "data:image/webp;base64,UklGRhgAAABXRUJQVlA4TAwAAAAvAAAAAKh5K4rb/wA=" },
    ]),
  ).toBe(true);
});
