// A small reader for Rust source, enough to find the sentences the engine writes for people.
// No dependency. It does not understand Rust; it understands strings, comments, brackets and the
// few call shapes `scripts/said.mjs` asks about.

/** Turns Rust source into tokens: strings (already unescaped), identifiers, numbers and punctuation. */
export function lex(src) {
  const out = [];
  let i = 0;
  const n = src.length;
  const isId = (c) => /[A-Za-z0-9_]/.test(c);
  while (i < n) {
    const c = src[i];
    if (c === "\n" || c === " " || c === "\t" || c === "\r") {
      i++;
      continue;
    }
    if (c === "/" && src[i + 1] === "/") {
      while (i < n && src[i] !== "\n") i++;
      continue;
    }
    if (c === "/" && src[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < n && depth) {
        if (src[i] === "/" && src[i + 1] === "*") (depth++, (i += 2));
        else if (src[i] === "*" && src[i + 1] === "/") (depth--, (i += 2));
        else i++;
      }
      continue;
    }
    // Raw strings: r"..", r#".."#, also br"..".
    const raw = /^b?r(#*)"/.exec(src.slice(i, i + 12));
    if (raw) {
      const hashes = raw[1];
      const start = i + raw[0].length;
      const end = src.indexOf('"' + hashes, start);
      const at = i;
      out.push({ k: "str", v: src.slice(start, end), at, raw: true, byte: raw[0].startsWith("b") });
      i = end + 1 + hashes.length;
      continue;
    }
    if (c === '"' || (c === "b" && src[i + 1] === '"')) {
      const at = i;
      const byte = c === "b";
      i += byte ? 2 : 1;
      let v = "";
      while (i < n && src[i] !== '"') {
        if (src[i] === "\\") {
          const e = src[i + 1];
          if (e === "\n" || e === "\r") {
            i += 2;
            while (i < n && /\s/.test(src[i])) i++;
            continue;
          }
          if (e === "n") v += "\n";
          else if (e === "t") v += "\t";
          else if (e === "r") v += "\r";
          else if (e === "0") v += "\0";
          else if (e === "u") {
            const close = src.indexOf("}", i);
            v += String.fromCodePoint(parseInt(src.slice(i + 3, close), 16));
            i = close + 1;
            continue;
          } else if (e === "x") {
            v += String.fromCharCode(parseInt(src.slice(i + 2, i + 4), 16));
            i += 4;
            continue;
          } else v += e;
          i += 2;
          continue;
        }
        v += src[i++];
      }
      i++;
      out.push({ k: "str", v, at, byte });
      continue;
    }
    if (c === "'") {
      // A character literal or a lifetime.
      const m = /^'(\\u\{[0-9a-fA-F]+\}|\\.|[^\\'])'/.exec(src.slice(i, i + 12));
      if (m) {
        out.push({ k: "chr", v: m[0], at: i });
        i += m[0].length;
        continue;
      }
      const l = /^'[A-Za-z_]\w*/.exec(src.slice(i, i + 40));
      if (l) {
        out.push({ k: "life", v: l[0], at: i });
        i += l[0].length;
        continue;
      }
    }
    if (/[A-Za-z_]/.test(c)) {
      let j = i;
      while (j < n && isId(src[j])) j++;
      out.push({ k: "id", v: src.slice(i, j), at: i });
      i = j;
      continue;
    }
    if (/[0-9]/.test(c)) {
      let j = i;
      while (j < n && /[0-9A-Za-z_.]/.test(src[j]) && !(src[j] === "." && !/[0-9]/.test(src[j + 1] ?? ""))) j++;
      out.push({ k: "num", v: src.slice(i, j), at: i });
      i = j;
      continue;
    }
    if (c === ":" && src[i + 1] === ":") {
      out.push({ k: "p", v: "::", at: i });
      i += 2;
      continue;
    }
    if (c === "=" && src[i + 1] === ">") {
      out.push({ k: "p", v: "=>", at: i });
      i += 2;
      continue;
    }
    out.push({ k: "p", v: c, at: i });
    i++;
  }
  return out;
}

const OPEN = { "(": ")", "[": "]", "{": "}" };
/** For every opening bracket, the index of its closing one (and back). */
export function pair(tokens) {
  const m = new Array(tokens.length).fill(-1);
  const stack = [];
  tokens.forEach((t, i) => {
    if (t.k !== "p") return;
    if (OPEN[t.v]) stack.push(i);
    else if (t.v === ")" || t.v === "]" || t.v === "}") {
      const o = stack.pop();
      if (o !== undefined) (m[o] = i, (m[i] = o));
    }
  });
  return m;
}

/**
 * Tokens of the code that ships: drops everything under `#[cfg(test)]` and `#[test]` items.
 * Returns the kept tokens.
 */
export function withoutTests(tokens) {
  const m = pair(tokens);
  const keep = new Array(tokens.length).fill(true);
  for (let i = 0; i < tokens.length; i++) {
    if (!(tokens[i].v === "#" && tokens[i + 1]?.v === "[")) continue;
    const close = m[i + 1];
    if (close < 0) continue;
    const attr = tokens
      .slice(i + 2, close)
      .map((t) => t.v)
      .join("");
    const isTest = /^cfg\(test\)$|^test$|^tokio::test|^cfg\(all\(test|^cfg\(any\(test/.test(attr);
    if (!isTest) continue;
    // Skip to the end of the item the attribute is on: its `{ ... }` block, or the next `;`.
    let j = close + 1;
    while (j < tokens.length && tokens[j].v === "#" && tokens[j + 1]?.v === "[") j = m[j + 1] + 1;
    let end = j;
    while (end < tokens.length) {
      const t = tokens[end];
      if (t.k === "p" && t.v === "{") {
        end = m[end];
        break;
      }
      if (t.k === "p" && t.v === ";") break;
      if (t.k === "p" && (t.v === "(" || t.v === "[")) end = m[end];
      end++;
    }
    for (let k = i; k <= end && k < tokens.length; k++) keep[k] = false;
  }
  return tokens.filter((_, i) => keep[i]);
}

/** Splits the tokens between `open+1` and `close-1` at top-level commas. Returns [from, to) ranges. */
export function args(tokens, m, open) {
  const close = m[open];
  const parts = [];
  let from = open + 1;
  for (let i = open + 1; i < close; i++) {
    const t = tokens[i];
    if (t.k === "p" && OPEN[t.v]) {
      i = m[i];
      continue;
    }
    if (t.k === "p" && t.v === ",") {
      parts.push([from, i]);
      from = i + 1;
    }
  }
  if (from < close) parts.push([from, close]);
  return parts;
}
