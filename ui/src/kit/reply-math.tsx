import { createElement, type ReactElement, type ReactNode } from "react";

// A bounded subset of TeX, typeset by the browser. No macros, attributes,
// evaluation or HTML. If any part is unfamiliar, keep the entire expression.
const operators = new Map(
  Object.entries({
    times: "×",
    cdot: "⋅",
    div: "÷",
    pm: "±",
    approx: "≈",
    neq: "≠",
    le: "≤",
    leq: "≤",
    ge: "≥",
    geq: "≥",
    sum: "∑",
    infty: "∞",
    to: "→",
    "%": "%",
  }),
);
const symbols = new Map(
  Object.entries({
    alpha: "α",
    beta: "β",
    gamma: "γ",
    delta: "δ",
    Delta: "Δ",
    theta: "θ",
    pi: "π",
    sigma: "σ",
    mu: "μ",
  }),
);

function formula(source: string) {
  if (source.length > 1024 || /[^\S \n\r\t]|\p{Cf}/u.test(source)) return;
  let index = 0;
  let count = 0;
  const take = (pattern: RegExp) => {
    pattern.lastIndex = index;
    const match = pattern.exec(source);
    if (match) index = pattern.lastIndex;
    return match?.[0];
  };
  const skip = () => take(/\s+/y);
  function atom(depth: number, script = false): ReactElement | undefined {
    skip();
    if (++count > 192 || depth > 12) return;
    const key = index;
    if (take(/\{/y)) {
      const group = row(depth + 1);
      if (!group || !take(/\}/y)) return;
      return group;
    }
    const command = take(/\\(?:[A-Za-z]+|%)/y)?.slice(1);
    if (command) {
      if (operators.has(command)) return createElement("mo", { key }, operators.get(command));
      if (symbols.has(command)) return createElement("mi", { key }, symbols.get(command));
      if (command === "text" || command === "mathrm") {
        skip();
        const text = take(/\{[^{}\\\p{Cc}]+\}/uy);
        return text ? createElement("mtext", { key }, text.slice(1, -1)) : undefined;
      }
      if (command !== "frac" && command !== "sqrt") return;
      skip();
      if (source[index] !== "{") return;
      const first = atom(depth + 1);
      if (!first) return;
      if (command === "sqrt") return createElement("msqrt", { key }, first);
      skip();
      if (source[index] !== "{") return;
      const second = atom(depth + 1);
      return second ? createElement("mfrac", { key }, first, second) : undefined;
    }
    const n = take(script ? /\d/y : /\d+(?:\.\d+)?/y);
    if (n) return createElement("mn", { key }, n);
    const name = take(/\p{L}\p{M}*/uy);
    if (name) return createElement("mi", { key }, name);
    const op = take(/[+\-−=<>≤≥≠≈×÷*/(),.₹%:]/y);
    if (op) return createElement("mo", { key }, op === "-" ? "−" : op);
  }
  function row(depth: number): ReactElement | undefined {
    const key = index;
    const items: ReactElement[] = [];
    skip();
    while (index < source.length && source[index] !== "}") {
      const start = index;
      const base = atom(depth);
      if (!base) return;
      skip();
      let sub, sup;
      while (source[index] === "_" || source[index] === "^") {
        const kind = source[index++];
        const value = atom(depth, true);
        if (!value || (kind === "_" ? sub : sup)) return;
        if (kind === "_") sub = value;
        else sup = value;
        skip();
      }
      items.push(
        sub && sup
          ? createElement("msubsup", { key: start }, base, sub, sup)
          : sub || sup
            ? createElement(sub ? "msub" : "msup", { key: start }, base, sub ?? sup)
            : base,
      );
    }
    if (items.length) return createElement("mrow", { key }, items);
  }
  const result = row(0);
  return index === source.length ? result : undefined;
}

export function replyMath(source: string, display = true) {
  const body = formula(source);
  if (!body) return;
  return (
    <span
      className={
        display
          ? "my-2 block max-w-full overflow-x-auto py-2 [&_math]:mx-auto [&_math]:w-max"
          : "inline-block max-w-full overflow-x-auto align-middle"
      }
      tabIndex={display || source.length > 32 ? 0 : undefined}
      title={source}
      dir="ltr"
    >
      {createElement("math", { display: display ? "block" : "inline" }, body)}
    </span>
  );
}

// Only called on Markdown text nodes. Never reinterpret a link, a code span
// or two dollar prices as math. Markdown has already unescaped punctuation.
export function proseMath(raw: string, text: string): ReactNode {
  if (!/[$\\]/.test(raw) || raw.length > 32000) return text;
  const unescape = (s: string) => s.replace(/\\([()[\]%$])/g, "$1");
  if (unescape(raw) !== text) return text;
  const matches =
    /(?<![\\$])(?:\$\$([^$]{1,1024})\$\$|\\\[([\s\S]{1,1024}?)\\\]|\\\((.{1,1024}?)\\\)|\$(?!\s)([^$\n]{1,1024})(?<!\s)\$(?![\d$]))/g;
  const result: ReactNode[] = [];
  let last = 0;
  for (const match of raw.matchAll(matches)) {
    const source = match[1] ?? match[2] ?? match[3] ?? match[4]!;
    if (match[4] && !/[\\^_=+*/<>−×÷-]|^\p{L}$/u.test(source)) continue;
    const math = replyMath(source, !!(match[1] || match[2]));
    if (result.length >= 64) return text;
    result.push(unescape(raw.slice(last, match.index)), <span key={match.index}>{math ?? match[0]}</span>);
    last = match.index + match[0].length;
  }
  return last ? [...result, unescape(raw.slice(last))] : text;
}
