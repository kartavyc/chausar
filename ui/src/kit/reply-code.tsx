import type { ReactNode } from "react";

// A reading aid, never a language runtime. Only our own spans are emitted and
// all gaps (including indentation) come straight from the original source.
const javascript = new Set(
  "async await break case catch class const continue default else export extends false finally for from function if import in interface let new null of return static switch this throw true try type undefined var while yield".split(
    " ",
  ),
);
const python = new Set(
  "and as async await break class continue def elif else except False finally for from if import in is lambda None not or pass raise return True try while with yield".split(
    " ",
  ),
);
const sql = new Set(
  "ALL AND AS ASC AVG BY CASE COUNT CREATE DELETE DESC DISTINCT ELSE END FALSE FROM GROUP HAVING IN INNER INSERT INTO IS JOIN LEFT LIKE LIMIT MAX MIN NOT NULL ON OR ORDER OUTER RIGHT SELECT SET SUM TABLE THEN TRUE UNION UPDATE VALUES WHEN WHERE WITH".split(
    " ",
  ),
);
const json = new Set(["true", "false", "null"]);
const shell = new Set("case do done echo else esac exit export fi for function if in then while".split(" "));

function vocabulary(language: string) {
  if (/^(js|jsx|ts|tsx|javascript|typescript)$/.test(language)) return javascript;
  if (/^(python|py)$/.test(language)) return python;
  if (/^(sh|bash|zsh|shell)$/.test(language)) return shell;
  if (language === "sql") return sql;
  if (language === "json") return json;
}

export function replyCode(text: string, language: string): ReactNode {
  const words = vocabulary(language);
  if (!words || text.length > 32000) return text;
  const line = words === python || words === shell ? "#" : words === sql ? "--" : "//";
  const tokens = /[a-zA-Z_$][\w$]*|\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?|["'`]|\/\*|\/\/|--|#/g;
  const out: ReactNode[] = [];
  let start = 0;
  for (let match; (match = tokens.exec(text));) {
    const token = match[0];
    const pos = match.index;
    let style: string;
    if (token === line && words !== json) {
      const end = text.indexOf("\n", tokens.lastIndex);
      tokens.lastIndex = end < 0 ? text.length : end;
      style = "text-mute italic";
    } else if (token === "/*" && (words === javascript || words === sql)) {
      const end = text.indexOf("*/", tokens.lastIndex);
      tokens.lastIndex = end < 0 ? text.length : end + 2;
      style = "text-mute italic";
    } else if (/^["'`]$/.test(token)) {
      while (tokens.lastIndex < text.length) {
        const ch = text[tokens.lastIndex++];
        if (ch === token || (ch === "\n" && token !== "`")) break;
        if (ch === "\\" && tokens.lastIndex < text.length) tokens.lastIndex++;
      }
      style = "text-prod";
    } else if (/^\d/.test(token)) style = "text-sales";
    else if (words.has(words === sql ? token.toUpperCase() : token)) style = "font-semibold text-mkt";
    else continue;
    if (out.length >= 3000) return text;
    out.push(
      text.slice(start, pos),
      <span key={pos} className={style}>
        {text.slice(pos, tokens.lastIndex)}
      </span>,
    );
    start = tokens.lastIndex;
  }
  return [...out, text.slice(start)];
}
