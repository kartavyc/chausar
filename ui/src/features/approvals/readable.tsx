/**
 * Data a request carries, as a list a person can read: every value on a line of its own under the
 * names that lead to it. Nothing is left out and nothing is shown as code.
 */
import { Fragment } from "react";
import { t } from "@/i18n";
import { nice } from "@/kit";
import { isMoney, show } from "@/kit/view";

/** A field's name in words: `rawInput` and `raw_input` both read "Raw input". */
export const words = (key: string) => nice(key.replaceAll(/([a-z])([A-Z])/g, "$1 $2").toLowerCase());

export type Leaf = { path: string[]; value: unknown };

/** Every plain value in it, with the names that lead there. Lists are counted from one. */
export function leaves(v: unknown, path: string[] = []): Leaf[] {
  if (v === null || v === undefined || v === "") return [];
  if (typeof v !== "object" || isMoney(v)) return [{ path, value: v }];
  if (Array.isArray(v)) {
    if (v.every((x) => x === null || typeof x !== "object"))
      return v.length ? [{ path, value: v.join(", ") }] : [];
    return v.flatMap((x, i) => leaves(x, v.length > 1 ? [...path, String(i + 1)] : path));
  }
  return Object.entries(v as Record<string, unknown>).flatMap(([k, x]) => leaves(x, [...path, k]));
}

const label = (path: string[]) => path.map((p) => (/^\d+$/.test(p) ? p : t(words(p)))).join(" › ");

/** As a list of names and values. */
export function Readable({
  value,
  items,
  className,
}: {
  value?: unknown;
  items?: Leaf[];
  className?: string;
}) {
  const all = items ?? leaves(value);
  if (!all.length) return null;
  return (
    <dl
      className={
        className ?? "grid grid-cols-[minmax(0,30%)_minmax(0,1fr)] wrap-anywhere gap-x-4 gap-y-1 text-sm"
      }
    >
      {all.map((l, i) => (
        <Fragment key={i}>
          <dt className="text-mute">{l.path.length ? label(l.path) : t("Value")}</dt>
          <dd className="min-w-0 whitespace-pre-wrap wrap-anywhere">{show(l.value)}</dd>
        </Fragment>
      ))}
    </dl>
  );
}
