import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Connection } from "@/contracts";
import { serverAndPort } from "@/features/connections/mail-manual";
import { usableSuggestion } from "@/features/connections/mail-lookup";
import { MailForm } from "@/features/connections/mail-setup";
import { AttachmentChoices } from "@/features/inbox/mail-attachments";
import { mailContent, previewKind } from "@/features/inbox/mail-preview";
import { MailPreviewView } from "@/features/inbox/mail-preview-view";
import { prefs } from "@/kit/prefs";

afterEach(() => prefs.set({ ...prefs.get(), language: "en" }));

const part = { name: "bill.csv", section: "2", reference: "reviewed", available: true };
function content(name: string, raw: string | Buffer) {
  const choice = { ...part, name };
  return mailContent(choice, { ...choice, base64: Buffer.from(raw).toString("base64") });
}

it("keeps literal invoice values, quoted lines, blank fields and escaped quotes", () => {
  expect(content("bill.CSV", '\uFEFFcode,client,note\r\n0001,"Desk, Inc.","a\nb ""c"""\r\n2,,\r\n')).toEqual({
    kind: "table",
    rows: [
      ["code", "client", "note"],
      ["0001", "Desk, Inc.", 'a\nb "c"'],
      ["2", "", ""],
    ],
  });
  expect(content("prices.tsv", "item\t1,999\t0\n")).toEqual({
    kind: "table",
    rows: [["item", "1,999", "0"]],
  });
});

it("reads explicit Excel separators and Unicode price lists without converting codes or rupees", () => {
  expect(content("rates.csv", 'sep=;\r\ncode;price\n0003;"₹1,250"')).toEqual({
    kind: "table",
    rows: [
      ["code", "price"],
      ["0003", "₹1,250"],
    ],
  });
  expect(content("rates.tsv", Buffer.from("\uFEFFचाय\t₹250", "utf16le"))).toEqual({
    kind: "table",
    rows: [["चाय", "₹250"]],
  });
  expect(() => content("sheet.csv", "sep=;\n")).toThrow("unsupported");
  expect(previewKind({ ...part, name: "invoice.XLSX" })).toBe("workbook");
});

it("keeps markup, URLs and formulas as text in both readers, with bounded pages", () => {
  const data = "<img src=https://outside.invalid>\n=SUM(1)\n" + "item\n".repeat(24);
  for (const name of ["bill.csv", "note.txt"]) {
    const html = renderToStaticMarkup(<MailPreviewView name={name} content={content(name, data)} />);
    expect(html).not.toMatch(/<(?:a |img|iframe|object|script|embed)/);
    expect(html).toContain("&lt;img");
    expect(html).toContain("=SUM(1)");
    if (name.endsWith("csv")) {
      expect(html).toContain("Rows 1 to 25 of 26");
      expect(html.match(/<tr /g)).toHaveLength(25);
    }
  }
});

it("rejects stale bytes, malformed text and unsupported formats without opening anything", () => {
  for (const name of ["bill.pdf", "bill.svg", "bill.html", "bill.xlsm", "bill.xls", "bill.csv.exe"]) {
    expect(previewKind({ ...part, name })).toBeUndefined();
    expect(() => content(name, "anything")).toThrow("unsupported");
  }
  for (const raw of ['"missing end', 'x"y', '"x"y', "a\0b", "a\u202eb", Buffer.from([0xff]), "  "])
    expect(() => content("bad.csv", raw)).toThrow("unsupported");
  for (const patch of [
    { section: "3" },
    { name: "other.csv" },
    { reference: "expired" },
    { base64: "!!!!" },
    { base64: "YQ" },
  ])
    expect(() => mailContent(part, { ...part, base64: btoa("a,b"), ...patch })).toThrow("verified");
  expect(previewKind({ ...part, available: false })).toBeUndefined();
});

it("limits text, table shape, file size and image dimensions before display", () => {
  for (const raw of [
    "a".repeat(512 * 1024 + 1),
    ",".repeat(64),
    "a\n".repeat(5001),
    "a,b,c,d,e,f,g,h,i,j,k\n".repeat(4900),
    Buffer.alloc(4 * 1024 * 1024 + 1),
  ])
    expect(() => content("large.csv", raw)).toThrow("too large");
  const bytes = Buffer.from(png, "base64");
  bytes.writeUInt32BE(65535, 16);
  expect(() => content("large.png", bytes)).toThrow("too large");
});

const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
it("only uses fixed image types after checking the file structure", () => {
  const bytes = Buffer.from(png, "base64");
  expect(content("scan.PNG", bytes)).toEqual({ kind: "image", src: "data:image/png;base64," + png });
  expect(() => content("scan.jpg", bytes)).toThrow("unsupported");
  expect(() => content("scan.png", bytes.subarray(0, -4))).toThrow("unsupported");
  expect(() => content("scan.jpg", "<svg onload='x'/>")).toThrow("unsupported");
  const animated = Buffer.from(bytes);
  animated.write("acTL", 37);
  expect(() => content("scan.png", animated)).toThrow("unsupported");
});

it("shows only available previews and gives actionable Hindi size guidance", () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  const choose = vi.fn();
  const html = renderToStaticMarkup(
    <AttachmentChoices
      choices={[
        part,
        { ...part, section: "3", wire_bytes: 7 * 1024 * 1024, available: false },
        { ...part, section: "4", name: "scan.jpeg" },
        { ...part, section: "5", name: "note.txt" },
        { ...part, section: "6", name: "bill.pdf", pdf_preview: true },
      ]}
      choose={choose}
      preview={choose}
    />,
  );
  expect(html).toContain("तालिका देखें");
  expect(html).toContain("तस्वीर देखें");
  expect(html).toContain("टेक्स्ट देखें");
  expect(html).toContain("PDF देखें");
  expect(html).toContain("छोटी कॉपी माँगें");
  const table = renderToStaticMarkup(
    <MailPreviewView name="bill.csv" content={content("bill.csv", "a,b")} />,
  );
  for (const label of ["तालिका में खोजें", "पिछला", "अगला", "कुल 1 में से पंक्तियाँ 1 से 1"])
    expect(table).toContain(label);
  expect(choose).not.toHaveBeenCalled();
});

it("uses only a complete provider-supplied name and port for paste", () => {
  expect(serverAndPort(" Mail.Shop.example:587 ")).toEqual({ host: "Mail.Shop.example", port: "587" });
  for (const raw of [
    "mail.example",
    "a..b:993",
    "-site.example:993",
    "a@b.example:993",
    "https://host.example:993",
    "x:0",
    "x:65536",
    "x:993\ny:587",
    "x:993/path",
    "x:993?x",
  ])
    expect(serverAndPort(raw)).toBeUndefined();
});

it("discards unexpected lookup sources, destinations and security modes", () => {
  const good = {
    source: "autoconfig.shop.example",
    imap_host: "in.shop.example",
    imap_port: 993,
    smtp_host: "out.service.example",
    smtp_port: 587,
  };
  expect(usableSuggestion("shop.example", good)).toBe(true);
  for (const patch of [
    { source: "autoconfig.other.example" },
    { imap_host: "https://service.example" },
    { smtp_host: "127.0.0.1" },
    { smtp_host: "a.internal" },
    { imap_port: 587 },
    { smtp_port: 25 },
  ])
    expect(usableSuggestion("shop.example", { ...good, ...patch })).toBe(false);
});

it("offers local setup help and flags custom servers even on a known domain", () => {
  const account: Connection = {
    id: "mail",
    workspace_id: "ws",
    label: "Office",
    connector: "mail",
    method: "password",
    state: "signing_in",
    created_at: 1,
    updated_at: 2,
    orphaned: false,
    scopes: [],
    config: { address: "desk@fastmail.com", imap_host: "mail.other.example" },
  };
  const form = () => renderToStaticMarkup(<MailForm account={account} busy={false} />);
  const html = form();
  expect(html).toContain("A server is outside fastmail.com");
  expect(html).toContain("Use the same server for SMTP");
  expect(html).toContain("Use SMTP port 587");
  expect(html).not.toContain("Find mail servers");
  expect(html.match(/type="submit"/g)).toHaveLength(1);
  expect(html.split("<textarea")[1]?.split("</textarea>")[0]).not.toMatch(/fastmail|mail.other|desk@/);
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(form()).toContain("ये सेटिंग कहाँ मिलेंगी?");
});

const jpeg =
  "/9j/wAALCAABAAEBAREA/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/9sAQwACAgICAgIDAgIDBQMDAwUGBQUFBQYIBgYGBgYICggICAgICAoKCgoKCgoKDAwMDAwMDg4ODg4PDw8PDw8PDw8P/90ABAAB/9oACAEBAAA/APwDr//Z";

it("accepts a one-pixel JPEG but refuses a missing end marker or an oversized frame", () => {
  const data = Buffer.from(jpeg, "base64");
  expect(content("scan.jpeg", data)).toEqual({ kind: "image", src: "data:image/jpeg;base64," + jpeg });
  expect(() => content("scan.jpg", data.subarray(0, -2))).toThrow("unsupported");
  const frame = data.indexOf(Buffer.from([255, 192]));
  expect(frame).toBeGreaterThan(0);
  data.writeUInt16BE(65535, frame + 5);
  expect(() => content("scan.jpg", data)).toThrow("too large");
});

it("accepts only bounded camera padding after the first JPEG end marker", () => {
  const data = Buffer.from(jpeg, "base64");
  for (const pad of [Buffer.alloc(4096), Buffer.from("  \0 ")]) {
    const padded = Buffer.concat([data, pad]);
    expect(content("scan.JPG", padded)).toEqual({
      kind: "image",
      src: "data:image/jpeg;base64," + padded.toString("base64"),
    });
  }
  for (const extra of [
    Buffer.alloc(4097),
    Buffer.from("\n"),
    Buffer.from(" PK"),
    data,
    Buffer.from([0xff, 0xd9]),
  ])
    expect(() => content("scan.jpeg", Buffer.concat([data, extra]))).toThrow("unsupported");
});

it("requires a nonempty JPEG scan and an end marker outside length-delimited metadata", () => {
  const data = Buffer.from(jpeg, "base64");
  const scan = data.indexOf(Buffer.from([0xff, 0xda]));
  expect(scan).toBeGreaterThan(0);
  const start = scan + 2 + data.readUInt16BE(scan + 2);
  const eoi = data.subarray(-2);
  const comment = Buffer.from([0xff, 0xfe, 0, 4, 0xff, 0xd9]);
  const withComment = Buffer.concat([data.subarray(0, scan), comment, data.subarray(scan)]);
  expect(content("scan.jpg", withComment).kind).toBe("image");
  for (const bad of [
    Buffer.concat([data.subarray(0, scan), eoi]),
    Buffer.concat([data.subarray(0, start), eoi]),
    Buffer.concat([withComment.subarray(0, -2), Buffer.alloc(30)]),
    Buffer.concat([data.subarray(0, -2), comment]),
  ])
    expect(() => content("scan.jpg", bad)).toThrow("unsupported");
});
