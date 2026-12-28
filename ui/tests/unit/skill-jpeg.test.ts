import { afterEach, expect, it, vi } from "vitest";
import { readSkill, skillFolders } from "@/features/market/skill-file";
import { inspectImage, storedImageSize } from "@/features/market/skill-image";
import { packSaveInput, readPack } from "@/features/market/skill-pack";
import { compareFiles, needsImageReview } from "@/features/market/skill-revision";

const doc = "---\nname: Proof\ndescription: Review a proof.\n---\nCheck the colors.";
const proof = "shared/Proof.JpEg";
function local(path: string, content: BlobPart, type = "") {
  const file = new File([content], path.split("/").at(-1)!, { type });
  Object.defineProperty(file, "webkitRelativePath", { value: path.includes("/") ? path : "" });
  return file;
}

function segment(marker: number, data: number[]) {
  return [255, marker, 0, data.length + 2, ...data];
}

// One gray pixel. A zero DC difference and end of block each use a single zero bit.
// In the color version the first component has four blocks and the others one each.
function jpeg({ color = false, width = 1, extra = [] as number[], quantizer = 1 } = {}) {
  const codes = [1, ...Array(15).fill(0), 0];
  return Buffer.from([
    255,
    216,
    ...segment(0xe0, [74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]),
    ...extra,
    ...segment(0xdb, [0, ...Array(64).fill(quantizer)]),
    ...segment(0xc0, [
      8,
      0,
      1,
      width >> 8,
      width & 255,
      ...(color ? [3, 1, 34, 0, 2, 17, 0, 3, 17, 0] : [1, 1, 17, 0]),
    ]),
    ...segment(0xc4, [0, ...codes, 16, ...codes]),
    ...segment(0xda, [...(color ? [3, 1, 0, 2, 0, 3, 0] : [1, 1, 0]), 0, 63, 0]),
    ...(color ? [0, 15] : [63]),
    255,
    217,
  ]);
}
const data = (bytes: Buffer) => "data:image/jpeg;base64," + bytes.toString("base64");

afterEach(() => vi.unstubAllGlobals());

it("reviews only linked JPEGs, preserves exact bytes across repair and requires review for same-size changes", async () => {
  const close = vi.fn();
  const decode = vi.fn().mockResolvedValue({ width: 1, height: 1, close });
  vi.stubGlobal("createImageBitmap", decode);
  const bytes = jpeg({ color: true });
  const unused = local("Kit/shared/other.jpg", jpeg());
  const readUnused = vi.spyOn(unused, "arrayBuffer");
  const [one, two] = await readPack(
    skillFolders([
      local("Kit/A/SKILL.md", doc + "\n![proof](../" + proof + ")"),
      local("Kit/B/SKILL.md", doc),
      local("Kit/" + proof, bytes),
      unused,
    ]),
  );
  if (!one || "error" in one) throw new Error("Expected a JPEG preview");
  expect(two).toMatchObject({ plan: { files: [] } });
  expect(readUnused).not.toHaveBeenCalled();
  const saved = packSaveInput("proof", one.plan, { kind: "install" });
  expect(saved.files).toEqual([{ path: proof, text: data(bytes) }]);
  expect(storedImageSize(proof, bytes.length)).toBe(data(bytes).length);
  expect(await inspectImage("a.jpg", data(jpeg()))).toEqual({
    format: "JPEG",
    width: 1,
    height: 1,
    size: jpeg().length,
  });
  const repaired = await readSkill([local("SKILL.md", saved.skill_md!)], { keep: saved.files });
  expect(repaired.files).toEqual(saved.files);
  const [row] = compareFiles(undefined, repaired);
  expect(needsImageReview([{ ...row!, old: data(bytes) }])).toBe(false);
  expect(needsImageReview([{ ...row!, old: data(jpeg({ color: true, quantizer: 2 })) }])).toBe(true);
  expect(close).toHaveBeenCalledTimes(3);
  expect(decode).toHaveBeenCalledTimes(3);
});

it("rejects metadata, extra frames, malformed tables, hidden data and oversized images before native decoding", async () => {
  const decode = vi.fn();
  vi.stubGlobal("createImageBitmap", decode);
  const valid = jpeg();
  const change = (at: number, value: number) => {
    const copy = Buffer.from(valid);
    copy[at] = value;
    return copy;
  };
  const marker = (id: number) => valid.indexOf(Buffer.from([255, id]));
  for (const bad of [
    Buffer.from("<svg/>"),
    ...[0xe0, 0xe1, 0xe2, 0xed, 0xfe, 0xda].map((tag) => jpeg({ extra: segment(tag, [1, 2, 3]) })),
    jpeg({ width: 0 }),
    jpeg({ width: 1025 }),
    jpeg({ quantizer: 0 }),
    change(18, 1), // JFIF thumbnail
    change(marker(0xc0) + 1, 0xc2), // progressive
    change(marker(0xc4) + 5, 2), // overfull Huffman tree
    change(marker(0xda) + 6, 17), // undefined tables
    change(valid.length - 3, 0), // invalid padding
    change(valid.length - 3, 255),
    valid.subarray(0, -1),
    Buffer.concat([valid, valid]),
    Buffer.concat([valid.subarray(0, -2), Buffer.from("extra"), valid.subarray(-2)]),
  ]) {
    await expect(
      readSkill([local("A/SKILL.md", doc), local("A/mark.jpg", bad, "image/jpeg")]),
    ).rejects.toThrow(/JPEG/);
    await expect(inspectImage("mark.jpeg", data(bad))).rejects.toThrow(/JPEG/);
  }
  const large = local("A/large.jpeg", new Uint8Array(200001));
  const readLarge = vi.spyOn(large, "arrayBuffer");
  await expect(readSkill([local("A/SKILL.md", doc), large])).rejects.toThrow(/JPEG/);
  expect(readLarge).not.toHaveBeenCalled();
  for (const text of [
    data(valid) + "\n",
    "https://example.invalid/image.jpg",
    data(valid).replace("jpeg", "webp"),
  ])
    await expect(readSkill([local("SKILL.md", doc)], { keep: [{ path: proof, text }] })).rejects.toThrow(
      /JPEG/,
    );
  expect(decode).not.toHaveBeenCalled();
});

it("requires decoded pixels with the declared dimensions", async () => {
  const close = vi.fn();
  vi.stubGlobal(
    "createImageBitmap",
    vi.fn().mockRejectedValueOnce(new Error()).mockResolvedValueOnce({ width: 2, height: 1, close }),
  );
  await expect(inspectImage(proof, data(jpeg()))).rejects.toThrow(/JPEG/);
  await expect(inspectImage(proof, data(jpeg()))).rejects.toThrow(/JPEG/);
  expect(close).toHaveBeenCalledOnce();
});
