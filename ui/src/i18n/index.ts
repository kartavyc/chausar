/**
 * Words on screen. English is the key, so code reads like the interface: `t("Needs you")`.
 * Hindi lives in `hi.ts` here for shared words and in `features/<area>/hi.ts` for an area's own.
 * A missing translation shows English. `npm run check` lists what is missing.
 */
import { prefs } from "@/kit/prefs";
import { hi as shared } from "./hi";

export type Words = Record<string, string>;
type Vars = Record<string, string | number>;

const areas = import.meta.glob<{ hi: Words }>("../features/*/hi.ts", { eager: true });
const packs: Record<string, Words> = {
  hi: Object.assign({}, shared, ...Object.values(areas).map((m) => m.hi)) as Words,
};

export const language = () => prefs.get().language;
/** BCP 47 locale for dates and numbers. Hindi keeps Latin digits, as Indian software does. */
export const locale = () => (language() === "hi" ? "hi-IN-u-nu-latn" : "en-IN");

export function t(text: string, vars?: Vars): string {
  const found = packs[language()]?.[text] ?? text;
  return vars ? found.replace(/\{(\w+)\}/g, (m, k: string) => String(vars[k] ?? m)) : found;
}
/** `tn(n, "1 thing needs you", "{n} things need you")`. */
export function tn(n: number, one: string, many: string, vars?: Vars): string {
  return t(n === 1 ? one : many, { n, ...vars });
}
