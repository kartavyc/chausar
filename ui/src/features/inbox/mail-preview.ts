import type { DownloadedMailAttachment, MailAttachment } from "@/contracts";
import { t } from "@/i18n";

const maxBytes = 4 * 1024 * 1024;
const maxText = 512 * 1024;
export class MailPreviewError extends Error {}
export class UnverifiedAttachment extends MailPreviewError {}

function invalid(): never {
  throw new UnverifiedAttachment(t("The selected attachment could not be verified."));
}

export function tooLarge(): never {
  throw new MailPreviewError(t("This file is too large to preview. Ask the sender for a smaller copy."));
}

export function attachmentBytes(pick: MailAttachment, result: DownloadedMailAttachment) {
  if (
    !pick.available ||
    result.section !== pick.section ||
    result.reference !== pick.reference ||
    result.name !== pick.name ||
    typeof result.base64 !== "string"
  )
    invalid();
  if (result.base64.length > 4 * Math.ceil(maxBytes / 3)) tooLarge();
  let raw: string;
  try {
    raw = atob(result.base64);
  } catch {
    invalid();
  }
  if (raw.length > maxBytes) tooLarge();
  if (btoa(raw) !== result.base64) invalid();
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

// A name only chooses which decoder to try. Never infer a browser content type from it.
export function previewKind(pick: MailAttachment) {
  if (!pick.available) return;
  if (pick.pdf_preview) return "pdf";
  if (/\.(png|jpe?g)$/i.test(pick.name)) return "image";
  if (/\.xlsx$/i.test(pick.name)) return "workbook";
  if (/\.(csv|tsv)$/i.test(pick.name)) return "table";
  if (/\.txt$/i.test(pick.name)) return "text";
}

export function unreadable() {
  return t("This file is damaged or in an unsupported format. Ask the sender for another copy.");
}

export function malformed(): never {
  throw new MailPreviewError(unreadable());
}

// Limit the work before handing a still image to the browser's image decoder.
// It can still reject corrupt pixel data, handled by the view's error state.
function dimensions(width: number, height: number) {
  if (!width || !height) malformed();
  if (width > 8192 || height > 8192 || width * height > 16_000_000) tooLarge();
}

function verifyPng(view: DataView) {
  if (view.byteLength < 57 || view.getUint32(0) !== 0x89504e47 || view.getUint32(4) !== 0x0d0a1a0a)
    malformed();
  let pixels = false;
  for (let i = 8; i + 12 <= view.byteLength;) {
    const length = view.getUint32(i);
    const tag = view.getUint32(i + 4);
    const next = i + 12 + length;
    if (next > view.byteLength) malformed();
    if (i === 8) {
      if (tag !== 0x49484452 || length !== 13) malformed(); // IHDR
      dimensions(view.getUint32(i + 8), view.getUint32(i + 12));
    } else if (tag === 0x49484452 || tag === 0x6163544c)
      malformed(); // duplicate header or animation
    else if (tag === 0x49444154 && length)
      pixels = true; // IDAT
    else if (tag === 0x49454e44) {
      if (length || !pixels || next !== view.byteLength) malformed();
      return;
    }
    i = next;
  }
  malformed();
}

// A scan can contain escaped FF bytes and restart markers. Stop at the next
// real marker, which may introduce another scan in a progressive JPEG.
function scanEnd(view: DataView, start: number): number {
  for (let i = start; i + 1 < view.byteLength; i++) {
    if (view.getUint8(i) !== 0xff) continue;
    const tag = view.getUint8(i + 1);
    if (tag === 0 || (tag >= 0xd0 && tag <= 0xd7)) i++;
    else if (i === start) malformed();
    else return i;
  }
  malformed();
}

function verifyJpeg(view: DataView) {
  const end = view.byteLength;
  if (end < 14 || view.getUint16(0) !== 0xffd8) malformed();
  let frame = false;
  let scanned = false;
  for (let i = 2; i + 2 <= end;) {
    if (view.getUint8(i++) !== 0xff) malformed();
    while (i < end && view.getUint8(i) === 0xff) i++;
    if (i === end) malformed();
    const tag = view.getUint8(i++);
    if (tag === 0xd9) {
      // Some cameras pad the final block. Never look past the first EOI for another one.
      if (!scanned || end - i > 4096) malformed();
      for (; i < end; i++) {
        const byte = view.getUint8(i);
        if (byte !== 0 && byte !== 0x20) malformed();
      }
      return;
    }
    if (tag === 0 || (tag >= 0xd0 && tag <= 0xd8) || i + 2 > end) malformed();
    const size = view.getUint16(i);
    if (size < 2 || i + size > end) malformed();
    if (tag === 0xda) {
      if (!frame || size < 6) malformed();
      i = scanEnd(view, i + size);
      scanned = true;
      continue;
    }
    if (tag >= 0xc0 && tag <= 0xcf && tag !== 0xc4) {
      if (frame || tag > 0xc2 || size < 8) malformed();
      dimensions(view.getUint16(i + 5), view.getUint16(i + 3));
      frame = true;
    }
    i += size;
  }
  malformed();
}

// Handle quoted fields, including line breaks and escaped quotes, in a single pass.
// Keep literal cell text (including leading zeros and formulas) and never guess a header.
function table(text: string, separator: string) {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  let closed = false;
  let count = 0;
  for (let i = 0; i <= text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === undefined) malformed();
      if (c !== '"') cell += c;
      else if (text[i + 1] === '"') {
        cell += '"';
        i++;
      } else {
        quoted = false;
        closed = true;
      }
    } else if (c === separator || c === "\r" || c === "\n" || c === undefined) {
      if (c === undefined && !row.length && !cell && !closed) break;
      if (++count > 50000 || row.length >= 64) tooLarge();
      row.push(cell);
      cell = "";
      closed = false;
      if (c !== separator) {
        if (rows.length >= 5000) tooLarge();
        rows.push(row);
        row = [];
        if (c === "\r" && text[i + 1] === "\n") i++;
      }
    } else if (closed) malformed();
    else if (c === '"') {
      if (cell) malformed();
      quoted = true;
    } else cell += c;
  }
  return rows;
}

export type MailContent =
  | { kind: "workbook"; sheets: { name: string; rows: string[][] }[] }
  | { kind: "image"; src: string }
  | { kind: "text"; text: string }
  | { kind: "table"; rows: string[][] };

export function mailContent(pick: MailAttachment, file: DownloadedMailAttachment): MailContent {
  const kind = previewKind(pick);
  if (!kind || kind === "pdf" || kind === "workbook") malformed();
  const data = attachmentBytes(pick, file);
  if (kind === "image") {
    const view = new DataView(data.buffer);
    if (/\.png$/i.test(pick.name)) {
      verifyPng(view);
      return { kind, src: "data:image/png;base64," + file.base64 };
    }
    verifyJpeg(view);
    return { kind, src: "data:image/jpeg;base64," + file.base64 };
  }
  if (data.length > maxText) tooLarge();
  let text: string;
  try {
    const encoding =
      data[0] === 0xff && data[1] === 0xfe
        ? "utf-16le"
        : data[0] === 0xfe && data[1] === 0xff
          ? "utf-16be"
          : "utf-8";
    text = new TextDecoder(encoding, { fatal: true }).decode(data);
  } catch {
    malformed();
  }
  if (!text.trim() || /[\p{Cc}\p{Bidi_Control}]/u.test(text.replace(/[\t\r\n]/g, ""))) malformed();
  if (kind === "text") return { kind, text };
  const separator = /\.csv$/i.test(pick.name) && /^sep=([,;\t|])(?:\r\n?|\n)/i.exec(text);
  if (separator) {
    const rows = table(text.slice(separator[0].length), separator[1]!);
    if (!rows.length) malformed();
    return { kind, rows };
  }
  return { kind, rows: table(text, /\.tsv$/i.test(pick.name) ? "\t" : ",") };
}
