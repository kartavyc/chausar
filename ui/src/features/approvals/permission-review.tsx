import type { Effect, Facts, Shown } from "@/contracts";
import { kinds } from "@/features/permissions/lines";
import { language, t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import { makeSaid } from "@/i18n/said-match";
import { permissionLimitsHi } from "./hi";
import { ShownList } from "./shown";

const limitsInHindi = makeSaid(permissionLimitsHi);
const unrestricted = {
  Tools: ["every tool", "Every tool"],
  For: ["every agent and workflow", "Every agent and workflow"],
  To: ["anyone", "Anyone"],
  Through: ["any account", "Any account"],
  About: ["anything", "Anything"],
} as const;

function value(label: string, text: string): string {
  if (label === "Rule" || label === "Switched on" || label === "Still asks") return engine(text);
  if (label === "Limits" && language() === "hi") return text.split("\n").map(limitsInHindi).join("\n");
  if (label === "Only when it") {
    return text
      .split(", ")
      .map((effect) => (Object.hasOwn(kinds, effect) ? t(kinds[effect as Effect]) : effect))
      .join(", ");
  }
  if (Object.hasOwn(unrestricted, label)) {
    const [original, localized] = unrestricted[label as keyof typeof unrestricted];
    if (text === original) return language() === "hi" ? t(localized) : original;
  }
  if (label === "Tools") {
    return text
      .split("\n")
      .map((line) => {
        const group = /^everything in ([\w.-]+)$/.exec(line);
        if (group) return t("Everything in {area}", { area: group[1]! });
        const tool = /^(.+) \(([\w.-]+)\)$/.exec(line);
        return tool ? `${engine(tool[1]!)} (${tool[2]})` : line;
      })
      .join("\n");
  }
  return text;
}

function savedEffects(scope?: string): string | undefined {
  if (!scope?.startsWith("{")) return undefined;
  try {
    const { effects } = JSON.parse(scope) as { effects?: unknown };
    if (Array.isArray(effects) && effects.every((effect) => typeof effect === "string"))
      return effects.join(", ");
  } catch {
    // A stamp can abbreviate a field. The comparison leaves its old value unknown.
  }
}

/** Chausar marks hidden characters in Shown.text. Its earlier value has no marked copy. */
const visibleBefore = (text: string) =>
  text.replace(/[\p{Cc}\p{Cf}\p{Z}\p{Variation_Selector}\u115f\u1160\u2800\u3164\uffa0]|\u034f/gu, (c) =>
    c === "\n" || c === " " ? c : `[U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}]`,
  );

/** Compare what the approval was bound to. A live policy lookup can read a different rule. */
export function PermissionReview({ facts, all }: { facts: Facts; all?: boolean }) {
  const shown = facts.shown ?? [];
  const trusted = shown.filter((item) => !item.written);
  if (!trusted.some((item) => item.label === "Rule") || !trusted.some((item) => item.label === "Tools")) {
    return <ShownList shown={shown} all={all} />;
  }

  const saved = facts.stamps?.find((stamp) => stamp.kind === "policies" && stamp.id === facts.object_id);
  const comparing = Boolean(saved || trusted.some((item) => item.before != null));
  const extras = shown
    .filter((item) => item.written || item.label === "Still asks")
    .map((item) =>
      item.written ? item : { ...item, before: undefined, text: value(item.label, item.text) },
    );
  const rows = trusted.filter((item) => item.label !== "Still asks");
  // This row is optional in the engine's proposal. The stamp can still name an old filter it removes.
  if (!rows.some((item) => item.label === "Only when it")) {
    rows.splice(rows.findIndex((item) => item.label === "Tools") + 1, 0, { label: "Only when it", text: "" });
  }

  function prior(item: Shown): string | undefined {
    if (item.before != null) return item.before;
    const fields = saved?.values;
    if (item.label === "Name") {
      const title = fields?.title;
      return title?.startsWith("(long text ") ? undefined : title;
    }
    if (item.label === "Switched on") {
      return fields?.enabled === "1" ? "yes" : fields?.enabled === "0" ? "no" : undefined;
    }
    if (item.label === "Only when it") return savedEffects(fields?.scope);
    // The engine supplies both values when an always-present scope row changes.
    return item.text;
  }

  const cell = (label: string, text: string | undefined) =>
    text === undefined
      ? t("Not recorded")
      : label === "Only when it" && text === ""
        ? t("No action type filter")
        : value(label, text);

  return (
    <div className="flex min-w-0 flex-col gap-2">
      <table className="w-full table-fixed rounded-md bg-inner text-left text-sm">
        <caption className="pb-1 text-left text-mute">{t("Standing permission in this workspace")}</caption>
        <thead className="border-b border-line">
          <tr>
            <th scope="col" className="w-1/4 px-2 py-2">
              <span className="sr-only">{t("Permission details")}</span>
            </th>
            {comparing && (
              <th scope="col" className="px-2 py-2 wrap-anywhere">
                {t("Existing permission")}
              </th>
            )}
            <th scope="col" className="px-2 py-2 wrap-anywhere">
              {t("Proposed permission")}
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((item, index) => {
            const before = comparing ? prior(item) : undefined;
            return (
              <tr key={`${item.label}-${index}`} className="border-b border-line last:border-0">
                <th scope="row" className="px-2 py-1.5 align-top font-medium wrap-anywhere text-mute">
                  {item.label === "Only when it" ? t("Action types") : engine(item.label)}
                </th>
                {comparing && (
                  <td className="px-2 py-1.5 align-top whitespace-pre-wrap wrap-anywhere">
                    {cell(item.label, before === undefined ? undefined : visibleBefore(before))}
                  </td>
                )}
                <td className="px-2 py-1.5 align-top whitespace-pre-wrap wrap-anywhere">
                  {item.display ?? cell(item.label, item.text)}
                  {item.warning && <p className="mt-1 font-medium">{engine(item.warning)}</p>}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {extras.length > 0 && <ShownList shown={extras} all={all} />}
    </div>
  );
}
