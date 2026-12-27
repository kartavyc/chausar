import { t } from "@/i18n";

function tooLarge(): never {
  throw new Error(
    t("Use a smaller export. Each file can be up to 8 MB, with 10,000 pages and 50,000 links in total."),
  );
}
function badCsv(): never {
  throw new Error(t("Check the headings, quotes and columns. Export a fresh CSV in UTF-8 and try again."));
}
function badXml(): never {
  throw new Error(
    t("Use an XML sitemap of pages or one web address per line. A sitemap index lists other files."),
  );
}

export function bounded(source: string) {
  const bytes = 8 * 1024 * 1024;
  if (source.length > bytes || new TextEncoder().encode(source).length > bytes) tooLarge();
  if (source.includes("\0") || source.includes("\ufffd"))
    throw new Error(t("Save the file as UTF-8 text and try again."));
  return source.trim();
}

export function pageLimit(n: number) {
  if (n > 10_000) tooLarge();
}

function separator(text: string) {
  let quoted = false;
  for (const c of text) {
    if (c === '"') quoted = !quoted;
    else if (!quoted && (c === "," || c === "\t" || c === ";")) return c;
    else if (!quoted && (c === "\n" || c === "\r")) break;
  }
  return ",";
}

// Stream rows. Do not split on newlines in quoted anchor text. Limit the
// shape as well as bytes, including ignored columns in a malformed file.
function* rows(text: string, limit: number) {
  const sep = separator(text);
  let row: string[] = [],
    start = 0,
    quoted = false,
    closed = false,
    count = 0;
  for (let i = 0; i <= text.length; i++) {
    const c = text[i];
    if (i - start > 65_536) tooLarge();
    if (quoted) {
      if (c === undefined) badCsv();
      if (c === '"') {
        if (text[i + 1] === '"') i++;
        else {
          quoted = false;
          closed = true;
        }
      }
      continue;
    }
    if (c === undefined || c === sep || c === "\r" || c === "\n") {
      if (row.length >= 128) tooLarge();
      if (row.length || c === sep || start !== i) {
        row.push(
          closed
            ? text
                .slice(start + 1, i - 1)
                .replaceAll('""', '"')
                .trim()
            : text.slice(start, i).trim(),
        );
        if (c !== sep) {
          if (++count > limit + 1) tooLarge();
          yield row;
          row = [];
        }
      }
      if (c === "\r" && text[i + 1] === "\n") i++;
      start = i + 1;
      closed = false;
    } else if (closed) badCsv();
    else if (c === '"') {
      if (i !== start) badCsv();
      quoted = true;
    }
  }
}

export function csvRows(text: string, limit: number) {
  const records = rows(text, limit);
  const names = records.next().value?.map((s: string) => s.toLowerCase().replace(/[ _-]+/g, " ")) ?? [];
  function column(...aliases: string[]) {
    let index = -1;
    names.forEach((name: string, i: number) => {
      if (aliases.includes(name)) {
        if (index !== -1) badCsv();
        index = i;
      }
    });
    return index;
  }
  return { column, records, width: names.length };
}

// We only need page <loc> elements. Avoid browser resource loading, nested
// image/video locations, document types, entity expansion and XML fetches.
function decodeLocation(text: string) {
  if (text.length > 8192) tooLarge();
  return text.replace(/&(?:amp;|lt;|gt;|quot;|apos;|#\d{1,7};|#x[a-f\d]{1,6};)?/gi, (code) => {
    const literal: Record<string, string> = {
      "&amp;": "&",
      "&gt;": ">",
      "&lt;": "<",
      "&quot;": '"',
      "&apos;": "'",
    };
    if (literal[code]) return literal[code];
    if (!code.startsWith("&#")) badXml();
    const n = Number(code.slice(2, -1).replace(/^x/i, "0x"));
    if (!Number.isInteger(n) || n > 0x10ffff || (n >= 0xd800 && n <= 0xdfff) || n < 32) badXml();
    return String.fromCodePoint(n);
  });
}

export function* sitemapPages(text: string) {
  if (!text.startsWith("<")) {
    let start = 0,
      n = 0;
    for (let i = 0; i <= text.length; i++) {
      if (i !== text.length && text[i] !== "\n" && text[i] !== "\r") continue;
      const line = text.slice(start, i).trim();
      start = i + 1;
      if (line) {
        pageLimit(++n);
        yield line;
      }
    }
    return;
  }
  const stack: string[] = [];
  let prefix = "",
    seenLocation = false;
  let cursor = 0,
    root = false,
    loc = false,
    content = "",
    count = 0;
  while (cursor < text.length) {
    const left = text.indexOf("<", cursor);
    if (left < 0) badXml();
    const body = text.slice(cursor, left);
    if (loc && content.length + body.length > 8192) tooLarge();
    if (loc) content += decodeLocation(body);
    else if (!stack.length && body.trim()) badXml();
    if (text.startsWith("<!--", left) || text.startsWith("<![CDATA[", left) || text.startsWith("<?", left)) {
      const comment = text.startsWith("<!--", left),
        cdata = text.startsWith("<![CDATA[", left);
      const end = comment ? "-->" : cdata ? "]]>" : "?>";
      const right = text.indexOf(end, left + (cdata ? 9 : comment ? 4 : 2));
      if (right < 0) badXml();
      if (cdata && loc) {
        if (content.length + right - left - 9 > 8192) tooLarge();
        content += text.slice(left + 9, right);
      }
      cursor = right + end.length;
      continue;
    }
    const close = text.indexOf(">", left + 1);
    if (close < 0 || close - left > 8192) badXml();
    cursor = close + 1;
    const tag = text.slice(left + 1, close).trim();
    const name = /^\/?([\w:.-]+)/.exec(tag)?.[1];
    if (!name || tag.includes("<")) badXml();
    const kind = name.split(":").at(-1);
    if (tag.startsWith("/")) {
      if (stack.pop() !== name || tag !== "/" + name) badXml();
      if (stack.length === 1 && name === prefix + "url" && !seenLocation) badXml();
      if (loc) {
        pageLimit(++count);
        yield content.trim();
        content = "";
        loc = false;
      }
      continue;
    }
    if (!stack.length) {
      if (root || kind !== "urlset") badXml();
      root = true;
      prefix = name.slice(0, -"urlset".length);
    }
    if (stack.length >= 32 || loc) badXml();
    const article = stack.length === 1 && name === prefix + "url";
    if (article) seenLocation = false;
    loc = stack.length === 2 && stack[1] === prefix + "url" && name === prefix + "loc";
    if (loc && seenLocation) badXml();
    if (loc) seenLocation = true;
    if (tag.endsWith("/")) {
      if (article || loc) badXml();
      continue;
    }
    stack.push(name);
  }
  if (stack.length || !root || !count) badXml();
}
