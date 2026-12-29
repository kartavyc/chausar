import { afterEach, expect, it, vi } from "vitest";
import { localPicture } from "@/features/agents/portrait-pixels";

afterEach(() => vi.unstubAllGlobals());

// Only the header is needed to prove that unsafe dimensions never reach the decoder.
function picture(width: number, height: number) {
  const header = new DataView(new ArrayBuffer(24));
  header.setUint32(0, 0x89504e47);
  header.setUint32(4, 0x0d0a1a0a);
  header.setUint32(8, 13);
  header.setUint32(12, 0x49484452);
  header.setUint32(16, width);
  header.setUint32(20, height);
  return new File([header.buffer], "sample.png", { type: "image/png" });
}

it("bounds local photos before reading, before decoding and again after decoding", async () => {
  const bitmap = { width: 6000, height: 4000, close: vi.fn() };
  const decode = vi.fn().mockResolvedValue(bitmap);
  vi.stubGlobal("createImageBitmap", decode);
  const large = new File([new ArrayBuffer(12 * 1024 * 1024 + 1)], "large.jpg");
  const read = vi.spyOn(large, "arrayBuffer");
  expect(await localPicture(large)).toBeNull();
  expect(read).not.toHaveBeenCalled();
  for (const file of [picture(0, 1), picture(8193, 1), picture(1, 8193), picture(6000, 4001)]) {
    expect(await localPicture(file)).toBeNull();
  }
  expect(decode).not.toHaveBeenCalled();
  expect(await localPicture(picture(4000, 6000))).toBe(bitmap);
  expect(decode).toHaveBeenCalledWith(expect.any(Blob), { imageOrientation: "from-image" });
  expect(bitmap.close).not.toHaveBeenCalled();
  bitmap.width++;
  expect(await localPicture(picture(4000, 6000))).toBeNull();
  expect(bitmap.close).toHaveBeenCalledOnce();
});
