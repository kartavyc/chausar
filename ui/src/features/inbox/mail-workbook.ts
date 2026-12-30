import type { DownloadedMailAttachment, MailAttachment } from "@/contracts";
import { readZip } from "@/kit/read-zip";
import { attachmentBytes, malformed, tooLarge, type MailContent } from "./mail-preview";

const spreadsheet = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const relations = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const packageRelations = "http://schemas.openxmlformats.org/package/2006/relationships";

function children(parent: Element, tag: string) {
  return Array.from(parent.children).filter(
    (node) => node.namespaceURI === parent.namespaceURI && node.localName === tag,
  );
}

function one(parent: Element, tag: string) {
  const nodes = children(parent, tag);
  if (nodes.length !== 1) malformed();
  return nodes[0]!;
}

function literal(value: string) {
  if (/[\p{Cc}\p{Bidi_Control}]/u.test(value.replace(/[\t\r\n]/g, ""))) malformed();
  return value;
}

// Only the text runs, never phonetic annotations, styles or hyperlinks.
function words(item: Element) {
  const runs = children(item, "r");
  return literal((runs.length ? runs : [item]).map((r) => one(r, "t").textContent).join(""));
}

function value(cell: Element, shared: string[]) {
  const formula = children(cell, "f");
  if (formula.length) {
    const source = one(cell, "f").textContent;
    // A shared formula follower has no expression. Do not present a cached total as verified.
    if (!source) malformed();
    return literal("=" + source);
  }
  const type = cell.getAttribute("t") ?? "n";
  if (type === "inlineStr") return words(one(cell, "is"));
  if (!cell.childElementCount) return "";
  const raw = literal(one(cell, "v").textContent);
  if (type === "s") {
    if (!/^\d+$/.test(raw)) malformed();
    return shared[Number(raw)] ?? malformed();
  }
  if (!["n", "str", "b", "d", "e"].includes(type)) malformed();
  return raw;
}

// Read ordinary XLSX sheets directly from the selected part. documents.table requires
// a workspace file, which would leave a second copy of the owner's private attachment.
export async function mailWorkbook(
  pick: MailAttachment,
  file: DownloadedMailAttachment,
  signal: AbortSignal,
): Promise<MailContent> {
  const bytes = attachmentBytes(pick, file);
  const files = await readZip(new Blob([bytes]), {
    limit: 4 * 1024 * 1024,
    maxFiles: 128,
    office: true,
    validPath: (path) =>
      path === "[Content_Types].xml" ||
      path.split("/").every((part) => part === ".rels" || /^[\w-][\w. -]*$/.test(part)),
    invalid: malformed,
    tooLarge,
  });
  const entries = new Map(files.map((entry) => [entry.webkitRelativePath.slice("archive/".length), entry]));
  async function xml(path: string, root: string, namespace = spreadsheet) {
    signal.throwIfAborted();
    const entry = entries.get(path);
    if (!entry) malformed();
    if (entry.size > 2 * 1024 * 1024) tooLarge();
    const data = await entry.arrayBuffer();
    signal.throwIfAborted();
    let source: string;
    try {
      source = new TextDecoder("utf-8", { fatal: true }).decode(data);
    } catch {
      malformed();
    }
    // Detached XML only. Reject declarations, entities and stylesheets before parsing.
    source = source.replace(/^<\?xml\s[^?]*\?>/, "");
    if (/<[!?]/.test(source)) malformed();
    if ((source.match(/</g)?.length ?? 0) > 160000) tooLarge();
    const doc = new DOMParser().parseFromString(source, "application/xml");
    const el = doc.documentElement;
    if (
      el.localName !== root ||
      el.namespaceURI !== namespace ||
      doc.getElementsByTagName("parsererror").length
    )
      malformed();
    return el;
  }

  const book = await xml("xl/workbook.xml", "workbook");
  const links = await xml("xl/_rels/workbook.xml.rels", "Relationships", packageRelations);
  const paths = new Map<string, string>();
  for (const link of children(links, "Relationship")) {
    if (link.getAttribute("Type") !== relations + "/worksheet") continue;
    const id = link.getAttribute("Id");
    const target = link.getAttribute("Target");
    if (
      !id ||
      paths.has(id) ||
      (link.hasAttribute("TargetMode") && link.getAttribute("TargetMode") !== "Internal") ||
      !target ||
      !/^(?:\/xl\/)?worksheets\/[\w-]+\.xml$/.test(target)
    )
      malformed();
    paths.set(id, target.startsWith("/") ? target.slice(1) : "xl/" + target);
  }
  const shared = entries.has("xl/sharedStrings.xml")
    ? children(await xml("xl/sharedStrings.xml", "sst"), "si").map(words)
    : [];
  const sheets = [];
  const names = new Set<string>();
  const used = new Set<string>();
  let cells = 0;
  let characters = 0;
  for (const sheet of children(one(book, "sheets"), "sheet")) {
    if (sheets.length >= 16) tooLarge();
    const name = literal(sheet.getAttribute("name") ?? "");
    const path = paths.get(sheet.getAttributeNS(relations, "id") ?? "");
    if (!name.trim() || name.length > 64 || names.has(name.toLowerCase()) || !path || used.has(path))
      malformed();
    used.add(path);
    names.add(name.toLowerCase());
    const data = one(await xml(path, "worksheet"), "sheetData");
    const rows: string[][] = [];
    for (const row of children(data, "row")) {
      const n = Number(row.getAttribute("r") ?? rows.length + 1);
      if (!Number.isSafeInteger(n) || n <= rows.length) malformed();
      if (n > 5000) tooLarge();
      while (rows.length < n - 1) rows.push([]);
      const line: string[] = [];
      for (const cell of children(row, "c")) {
        const ref = cell.getAttribute("r");
        let column = line.length;
        if (ref !== null) {
          const match = /^([A-Z]{1,3})([1-9]\d*)$/.exec(ref);
          if (!match || Number(match[2]) !== n) malformed();
          column = 0;
          for (const letter of match[1]!) column = column * 26 + letter.charCodeAt(0) - 64;
          if (--column < line.length) malformed();
        }
        cells += column + 1 - line.length;
        if (column >= 64 || cells > 50000) tooLarge();
        while (line.length < column) line.push("");
        const text = value(cell, shared);
        characters += text.length;
        if (characters > 512 * 1024) tooLarge();
        line.push(text);
      }
      rows.push(line);
    }
    sheets.push({ name, rows });
  }
  if (!sheets.length) malformed();
  return { kind: "workbook", sheets };
}
