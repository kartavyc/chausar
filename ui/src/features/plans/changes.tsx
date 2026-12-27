/** What changed between two versions: what it said before, what it says now, and what that does to the sums. */
import type { PlanChange, PlanSums } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Empty, Load, money } from "@/kit";
import { amount } from "./sums";
import { sectionName } from "./words";

/** Any part of a plan in words: sentences, lists of them, and small things with a few parts. */
export function inWords(v: unknown, currency?: string): string[] {
  if (v === null || v === undefined || v === "") return [];
  if (Array.isArray(v)) return v.flatMap((x) => inWords(x, currency).join(", ") || []);
  if (typeof v !== "object") return [String(v)];
  const o = v as Record<string, unknown>;
  // Where a number is from is shown with the figures themselves.
  const quiet = new Set(["basis", "claim", "fact", "checked", "definition"]);
  return Object.entries(o)
    .filter(([k]) => !quiet.has(k))
    .flatMap(([k, x]) =>
      k === "amount" && currency ? [amount(x as string | number, currency)] : inWords(x, currency),
    );
}

export function Difference({ changes, currency }: { changes: PlanChange[]; currency?: string }) {
  if (changes.length === 0) return <Empty title={t("Nothing in it changed")} />;
  return (
    <dl className="divide-y divide-line border-y border-line">
      {changes.map((c, i) => {
        const [before, after] = [inWords(c.before, currency), inWords(c.after, currency)];
        return (
          <div key={i} className="py-3">
            <dt className="font-medium">{sectionName(c.section)}</dt>
            {before.length > 0 && (
              <dd className="mt-1 text-mute">
                <span className="sr-only">{t("Before:")} </span>
                <del className="decoration-line-strong">{before.join("; ")}</del>
              </dd>
            )}
            {after.length > 0 && (
              <dd className="mt-1">
                <span className="sr-only">{t("Now:")} </span>
                {after.join("; ")}
              </dd>
            )}
          </div>
        );
      })}
    </dl>
  );
}
/** What is left in a month, before and after. */
export function SumsChange({ before, after }: { before?: PlanSums | null; after?: PlanSums | null }) {
  if (!before || !after || before.month.left.minor === after.month.left.minor) return null;
  return (
    <p className="nums mt-3">
      {t("Left in a month: {before} before, {after} now", {
        before: money(before.month.left),
        after: money(after.month.left),
      })}
    </p>
  );
}

export function Changes({ of, id, onClose }: { of: "option" | "plan"; id: string; onClose: () => void }) {
  const option = useOp("options.changes", { id }, { enabled: of === "option" });
  const plan = useOp("plans.changes", { id }, { enabled: of === "plan" });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("What changed")}
      width="md"
      actions={<Button onClick={onClose}>{t("Close")}</Button>}
    >
      {of === "option" ? (
        <Load query={option}>{(c) => <Shown {...c} />}</Load>
      ) : (
        <Load query={plan}>{(c) => <Shown {...c} />}</Load>
      )}
    </Dialog>
  );
}
function Shown(c: { why: string; changes: PlanChange[]; before?: PlanSums | null; after?: PlanSums | null }) {
  return (
    <>
      {c.why && <p className="mb-4">{c.why}</p>}
      <Difference changes={c.changes} currency={(c.after ?? c.before)?.month.left.currency} />
      <SumsChange before={c.before} after={c.after} />
    </>
  );
}
