/**
 * The engine writes some sentences in English: errors and what to do next, what an approval is for,
 * operation titles. `said(text)` shows one in the person's language when it came from a sentence
 * the engine is known to write (`scripts/said.mjs` lists them), and shows it unchanged otherwise.
 * Never use it on text a person, customer, agent or website wrote: a name, a message, a command.
 * How it matches, and what it never does with a value, is in `said-match.ts`.
 */
import { language } from "./index";
import { makeSaid, type Words } from "./said-match";

const crates = import.meta.glob<{ hi: Words }>("./said/hi/*.ts", { eager: true });
const hi = makeSaid(Object.assign({}, ...Object.values(crates).map((m) => m.hi)) as Words);

export function said(text: string): string;
export function said(text: string | null | undefined): string | undefined;
export function said(text: string | null | undefined): string | undefined {
  return text && language() === "hi" ? hi(text) : (text ?? undefined);
}
