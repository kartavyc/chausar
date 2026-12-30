import { expect, it } from "vitest";
import { writeBotZip } from "@/features/agents/bot-zip";
import { mailWorkbook } from "@/features/inbox/mail-workbook";

const pick = { name: "rates.xlsx", section: "2", reference: "reviewed", available: true };
function open(text: string, path = "xl/workbook.xml", signal = new AbortController().signal) {
  const bytes = writeBotZip([{ name: path, text }]);
  return mailWorkbook(pick, { ...pick, base64: Buffer.from(bytes).toString("base64") }, signal);
}

it("refuses declarations, processing instructions, invalid paths and unreadable archives before parsing", async () => {
  for (const xml of [
    '<!DOCTYPE workbook SYSTEM "https://example.invalid/"><workbook/>',
    '<?xml version="1.0"?><?xml-stylesheet href="https://example.invalid/"><workbook/>',
    '<!ENTITY sender "hidden"><workbook/>',
  ])
    await expect(open(xml)).rejects.toThrow("unsupported");
  await expect(open("x", "xl/../workbook.xml")).rejects.toThrow("unsupported");
  await expect(
    mailWorkbook(pick, { ...pick, base64: btoa("broken") }, new AbortController().signal),
  ).rejects.toThrow("unsupported");
  await expect(
    mailWorkbook(pick, { ...pick, section: "3", base64: btoa("broken") }, new AbortController().signal),
  ).rejects.toThrow("verified");
});

it("caps decompressed XML and honors dismissal before reading any sheet", async () => {
  await expect(open("x".repeat(2 * 1024 * 1024 + 1))).rejects.toThrow("too large");
  await expect(open("<a/>".repeat(160001))).rejects.toThrow("too large");
  await expect(open("x", "xl/workbook.xml", AbortSignal.abort())).rejects.toMatchObject({
    name: "AbortError",
  });
});
