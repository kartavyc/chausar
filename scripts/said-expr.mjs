// From the tokens of an expression, the English sentences it can produce, as templates with named
// holes: `"Send {what} to {who}."`. Plain strings and `format!` (inline, positional and named
// arguments, across line breaks); `if`, `match` and blocks give one template per branch.
// A value that is only a variable or a call has no template here: it is `dynamic`.
import { args } from "./said-lex.mjs";

/** A plain string is not a format string: its braces are text, so they are written `{{` and `}}`. */
const plain = (s) => s.replaceAll("{", "{{").replaceAll("}", "}}");
const WRAP = new Set(["into", "to_string", "to_owned", "clone", "as_str", "unwrap_or_default"]);

/** A hole's name, from the expression that fills it. Only a label for whoever writes the Hindi. */
function nameOf(tokens, from, to) {
  let i = to;
  const text = () => tokens.slice(from, to).map((t) => t.v);
  // Walk back over `.method(...)` calls to the thing they were called on.
  while (i > from) {
    const t = tokens[i - 1];
    if (t.v === ")") {
      // find opening
      let depth = 0;
      let j = i - 1;
      for (; j >= from; j--) {
        if (tokens[j].v === ")") depth++;
        else if (tokens[j].v === "(") {
          depth--;
          if (depth === 0) break;
        }
      }
      const method = tokens[j - 1];
      const dot = tokens[j - 2];
      if (method?.k === "id" && dot?.v === ".") {
        if (method.v === "len" || method.v === "count") return "count";
        if (method.v === "join") {
          i = j - 2;
          continue;
        }
        i = j - 2;
        continue;
      }
      return "value";
    }
    if (t.k === "id") {
      const v = t.v.toLowerCase();
      return /^[a-z_][a-z0-9_]*$/.test(v) && !["self", "ok", "some", "none"].includes(v) ? v : "value";
    }
    if (t.k === "num") return "number";
    if (t.k === "str") return "text";
    if (t.v === "?" || t.v === "]" || t.v === "&") {
      i--;
      continue;
    }
    break;
  }
  return text().length ? "value" : "value";
}

/**
 * What a local name stands for: `let from = match .. { Some(a) => format!(" from {a}"), None => ".." };`
 * When every branch is a literal or a `format!`, the sentence is written out once per branch, so
 * `"Send {what} to {to}{from}"` becomes the sentences the owner can really meet. Anything else stays a hole.
 */
function letOf(tokens, m, use, name, state, depth) {
  if (depth > 3) return null;
  for (let i = use - 1; i > 0; i--) {
    const t = tokens[i];
    if (t.k === "id" && t.v === "fn") return null;
    if (!(t.k === "id" && t.v === name)) continue;
    const before = tokens[i - 1];
    if (!(before?.v === "let" || (before?.v === "mut" && tokens[i - 2]?.v === "let"))) continue;
    // The binding must still be in scope where it is used: its block closes after the use.
    let open = i;
    let depthBack = 0;
    for (; open >= 0; open--) {
      const v = tokens[open];
      if (v.k !== "p") continue;
      if (v.v === "}") depthBack++;
      else if (v.v === "{") {
        if (depthBack === 0) break;
        depthBack--;
      }
    }
    if (open >= 0 && m[open] >= 0 && m[open] < use) continue;
    let eq = i + 1;
    while (eq < use && tokens[eq].v !== "=") eq++;
    let end = eq + 1;
    while (end < tokens.length && tokens[end].v !== ";") {
      if (tokens[end].k === "p" && "([{".includes(tokens[end].v)) end = m[end] < 0 ? end : m[end];
      end++;
    }
    const r = templates(tokens, m, eq + 1, end, state, depth + 1);
    return r.dynamic === 0 && r.templates.length && r.templates.length <= 8 ? r.templates : null;
  }
  return null;
}

/** `format!("..", args)` whose `(` is at `open`: the templates it can produce, or null. */
function formatVariants(tokens, m, open, state, depth) {
  const parts = args(tokens, m, open);
  if (!parts.length) return null;
  const [f0, f1] = parts[0];
  if (f1 - f0 !== 1 || tokens[f0].k !== "str") return null;
  const fmt = tokens[f0].v;
  const positional = [];
  const named = new Map();
  for (const [a, b] of parts.slice(1)) {
    if (tokens[a].k === "id" && tokens[a + 1]?.v === "=" && tokens[a + 2]?.v !== "=") {
      named.set(tokens[a].v, [a + 2, b]);
    } else positional.push([a, b]);
  }
  const { used, byExpr } = state;
  const unique = (base, key) => {
    if (key && byExpr.has(key)) return byExpr.get(key);
    const k = used.get(base) ?? 0;
    used.set(base, k + 1);
    const name = k ? `${base}${k + 1}` : base;
    if (key) byExpr.set(key, name);
    return name;
  };
  const exprKey = (a, b) =>
    tokens
      .slice(a, b)
      .map((t) => t.v)
      .join(" ");
  let variants = [""];
  const add = (text) => (variants = variants.map((v) => v + text));
  let next = 0;
  for (let i = 0; i < fmt.length; i++) {
    const c = fmt[i];
    if (c === "{" && fmt[i + 1] === "{") (add("{{"), i++);
    else if (c === "}" && fmt[i + 1] === "}") (add("}}"), i++);
    else if (c === "{") {
      const end = fmt.indexOf("}", i);
      if (end < 0) return null;
      const body = fmt.slice(i + 1, end);
      const ref = body.split(":")[0].trim();
      const spec = body.includes(":") ? body.slice(body.indexOf(":") + 1) : "";
      let name;
      let expr = null; // a plain local name this hole could be written out from
      if (ref === "" || /^\d+$/.test(ref)) {
        const e = positional[ref === "" ? next++ : Number(ref)];
        if (!e) return null;
        name = unique(nameOf(tokens, e[0], e[1]), "p:" + exprKey(...e));
        if (e[1] - e[0] === 1 && tokens[e[0]].k === "id") expr = [tokens[e[0]].v, e[0]];
      } else if (named.has(ref)) {
        const e = named.get(ref);
        name = unique(ref.toLowerCase(), "n:" + ref);
        if (e[1] - e[0] === 1 && tokens[e[0]].k === "id") expr = [tokens[e[0]].v, e[0]];
      } else {
        name = unique(ref.toLowerCase(), "n:" + ref); // an inline `{who}`
        expr = [ref, open];
      }
      const written = !spec.includes("?") && expr ? letOf(tokens, m, expr[1], expr[0], state, depth) : null;
      if (written && variants.length * written.length <= 24) variants = variants.flatMap((v) => written.map((w) => v + w));
      else add(`{${name.toLowerCase()}}`);
      i = end;
    } else add(c);
  }
  return variants;
}

/**
 * The templates an expression can produce: `{ templates: [string], dynamic: number }`.
 * `dynamic` counts branches that are not a literal or a `format!`.
 */
export function templates(tokens, m, from, to, state = { used: new Map(), byExpr: new Map() }, depth0 = 0) {
  const found = [];
  let dynamic = 0;
  const walk = (a, b, depth = 0) => {
    if (depth > 12) return void dynamic++;
    while (a < b && (tokens[a].v === "&" || tokens[a].v === "*")) a++;
    // trailing .into() and friends
    while (b - a > 3 && tokens[b - 1].v === ")" && tokens[b - 2].v === "(" && tokens[b - 3].k === "id" && WRAP.has(tokens[b - 3].v) && tokens[b - 4].v === ".") {
      b -= 4;
    }
    // trailing `?` or `.as_str()` have been handled; empty means nothing
    if (a >= b) return;
    const t = tokens[a];
    if (t.k === "str" && !t.byte && b - a === 1) return void found.push(plain(t.v));
    if (t.k === "id" && t.v === "format" && tokens[a + 1]?.v === "!" && tokens[a + 2]?.v === "(" && m[a + 2] === b - 1) {
      const f = formatVariants(tokens, m, a + 2, state, depth0);
      return void (f === null ? dynamic++ : found.push(...f));
    }
    if (t.k === "id" && t.v === "concat" && tokens[a + 1]?.v === "!" && tokens[a + 2]?.v === "(" && m[a + 2] === b - 1) {
      const ps = args(tokens, m, a + 2);
      if (ps.every(([x, y]) => y - x === 1 && tokens[x].k === "str")) return void found.push(plain(ps.map(([x]) => tokens[x].v).join("")));
      return void dynamic++;
    }
    if (t.v === "String" && tokens[a + 1]?.v === "::" && tokens[a + 2]?.v === "from" && tokens[a + 3]?.v === "(" && m[a + 3] === b - 1) return walk(a + 4, b - 1, depth + 1);
    if (t.v === "Some" && tokens[a + 1]?.v === "(" && m[a + 1] === b - 1) return walk(a + 2, b - 1, depth + 1);
    if (t.v === "(" && m[a] === b - 1) return walk(a + 1, b - 1, depth + 1);
    if (t.v === "{" && m[a] === b - 1) return block(a, b, depth);
    if (t.k === "id" && t.v === "if") return ifs(a, b, depth);
    if (t.k === "id" && t.v === "match") return matches(a, b, depth);
    if (t.k === "id" && t.v === "Cow" ) return void dynamic++;
    dynamic++;
  };
  const block = (a, b, depth) => {
    // the tail after the last top-level `;`
    let last = a + 1;
    for (let i = a + 1; i < b - 1; i++) {
      if (tokens[i].k === "p" && "([{".includes(tokens[i].v)) i = m[i];
      else if (tokens[i].v === ";") last = i + 1;
    }
    walk(last, b - 1, depth + 1);
  };
  const ifs = (a, b, depth) => {
    let i = a + 1;
    while (i < b && !(tokens[i].v === "{" )) {
      if (tokens[i].k === "p" && "([".includes(tokens[i].v)) i = m[i];
      i++;
    }
    if (i >= b) return void dynamic++;
    block(i, m[i] + 1, depth);
    const e = m[i] + 1;
    if (tokens[e]?.v === "else") {
      if (tokens[e + 1]?.v === "{") block(e + 1, m[e + 1] + 1, depth);
      else if (tokens[e + 1]?.v === "if") ifs(e + 1, b, depth + 1);
    }
  };
  const matches = (a, b, depth) => {
    let i = a + 1;
    while (i < b && tokens[i].v !== "{") {
      if (tokens[i].k === "p" && "([".includes(tokens[i].v)) i = m[i];
      i++;
    }
    if (i >= b) return void dynamic++;
    const close = m[i];
    let p = i + 1;
    while (p < close) {
      // pattern up to =>
      let q = p;
      while (q < close && tokens[q].v !== "=>") {
        if (tokens[q].k === "p" && "([{".includes(tokens[q].v)) q = m[q];
        q++;
      }
      if (q >= close) break;
      const s = q + 1;
      let e = s;
      if (tokens[s].v === "{") e = m[s] + 1;
      else {
        while (e < close && tokens[e].v !== ",") {
          if (tokens[e].k === "p" && "([{".includes(tokens[e].v)) e = m[e];
          e++;
        }
      }
      walk(s, e, depth + 1);
      p = e;
      if (tokens[p]?.v === ",") p++;
    }
  };
  walk(from, to);
  return { templates: found, dynamic };
}
