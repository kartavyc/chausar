/**
 * What a tool gave back, in pieces. The engine marks text from outside for the agent with
 * `<outside source="…">`. A person sees the mark as words, and never its raw form. Nothing inside can
 * end the mark early, because the engine defuses that (crates/agents/src/context.rs).
 */
export type Piece = {
  /** Where it came from, when it came from outside: a tool, an address or a person. */
  source?: string;
  value: unknown;
};
export type Output = { pieces: Piece[]; shown?: { n: number; all: number } };

const MARK = /<outside source="([^"]*)">\n([\s\S]*?)\n<\/outside>/g;
/** The engine's note for the agent about reading on. A person needs only how much this is. */
const CUT = /\n\n\[Showing (\d+) of (\d+) characters\.[^\]]*\]\s*$/;

export function readOutput(output: unknown): Output {
  // `runs.output` wraps the text it reads on with.
  const wrapped = (output as { text?: unknown } | null)?.text;
  const text = typeof output === "string" ? output : typeof wrapped === "string" ? wrapped : null;
  if (text === null || (typeof output !== "string" && !text.includes("<outside source=")))
    return { pieces: [{ value: output }] };
  const cut = CUT.exec(text);
  const all = cut ? text.slice(0, cut.index) : text;
  const pieces: Piece[] = [];
  let at = 0;
  const plain = (to: number) => {
    const value = all.slice(at, to).trim();
    if (value) pieces.push({ value });
  };
  for (const m of all.matchAll(MARK)) {
    plain(m.index);
    pieces.push({
      source: m[1] ?? "",
      value: data((m[2] ?? "").replaceAll(/&lt;(?=\s*\/?\s*outside)/gi, "<")),
    });
    at = m.index + m[0].length;
  }
  plain(all.length);
  return { pieces, shown: cut ? { n: Number(cut[1]), all: Number(cut[2]) } : undefined };
}
/** Data is easier to read set out line by line. Anything else stays as it was written. */
function data(text: string): unknown {
  if (!/^\s*[[{]/.test(text)) return text;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}
