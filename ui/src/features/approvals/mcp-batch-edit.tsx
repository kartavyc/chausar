import type { Approval, Facts, Shown } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox } from "@/kit";
import { actionName, mcpBatch } from "./mcp-batch";

type Values = Record<string, unknown>;

/** The bound actions the owner may leave out. Nothing is offered unless every reviewed action is
 * the one at the same place in the call, so removing one can never take out another. */
export function batchChoices(a: Approval) {
  const batch = mcpBatch(a);
  const tools = (a.input as Values | null)?.tools;
  if (
    !batch ||
    batch.actions.length < 2 ||
    !Array.isArray(tools) ||
    tools.length !== batch.actions.length ||
    batch.actions.some(({ name }, i) => (tools[i] as Values | null)?.tool_slug !== name)
  )
    return;
  return batch;
}

/** The same call without the removed actions. Everything left keeps its order and exact arguments. */
export function withoutActions(input: Values, removed: readonly number[]): Values {
  if (!removed.length || !Array.isArray(input.tools)) return input;
  return { ...input, tools: input.tools.filter((_, i) => !removed.includes(i)) };
}

const same = (a: Shown[], b: Shown[]) =>
  a.length === b.length &&
  a.every((row, i) => {
    const next = b[i]!;
    return (
      row.label === next.label &&
      row.text === next.text &&
      (row.digest ?? null) === (next.digest ?? null) &&
      Boolean(row.written) === Boolean(next.written)
    );
  });

/** The engine's new look must be the original review with only those actions gone: same server,
 * same tool and grant, same words. Anything else is a different request. */
export function sameBatchReview(a: Approval, removed: readonly number[], facts: Facts) {
  const before = batchChoices(a);
  const after = mcpBatch({ ...a, facts });
  const kept = before?.actions.filter((_, i) => !removed.includes(i));
  return Boolean(
    before &&
    after &&
    kept?.length &&
    facts.effect === a.facts.effect &&
    facts.object_id === a.facts.object_id &&
    (facts.content ?? null) === (a.facts.content ?? null) &&
    same(before.common, after.common) &&
    kept.length === after.actions.length &&
    kept.every(({ lines }, i) => same(lines, after.actions[i]!.lines)),
  );
}

/** Kept with the answer, so the agent is not told the whole batch went out. Numbers only: nothing
 * the requester wrote is repeated as the owner's words. */
export const removedNote = (removed: readonly number[], total: number) =>
  t("I removed these actions from the batch of {total}: {numbers}. They were not approved.", {
    total,
    numbers: removed
      .toSorted((a, b) => a - b)
      .map((i) => i + 1)
      .join(", "),
  });

export function BatchChoices({
  batch,
  removed,
  onChange,
  disabled,
}: {
  batch: NonNullable<ReturnType<typeof batchChoices>>;
  removed: readonly number[];
  onChange: (removed: number[]) => void;
  disabled?: boolean;
}) {
  const total = batch.actions.length;
  const left = total - removed.length;
  return (
    <fieldset className="flex min-w-0 flex-col gap-2 wrap-anywhere">
      <legend className="mb-1 font-medium">{t("Actions to include")}</legend>
      <p className="text-sm text-mute">
        {t("Clear any action you do not want. Keep at least one, or press “No” to decline them all.")}
      </p>
      {batch.actions.map(({ name, lines }, i) => {
        const out = removed.includes(i);
        const row = (label: string) => lines.find((s) => !s.written && s.label === label);
        // Two emails can look alike in a list, so each says where it goes, or what it posts.
        const about = row("To") ?? row("Chat channel") ?? row("Message");
        const text = about?.display ?? about?.text ?? "";
        return (
          <Checkbox
            key={i}
            checked={!out}
            disabled={disabled || (!out && left === 1)}
            onChange={(keep) => onChange(keep ? removed.filter((x) => x !== i) : [...removed, i])}
            label={
              t("{number} of {total} · {action}", { number: i + 1, total, action: actionName(name) }) +
              (text && ": " + (text.length > 80 ? text.slice(0, 80) + "…" : text))
            }
          />
        );
      })}
      {removed.length > 0 && (
        <p className="text-sm font-medium" role="status">
          {t("Removed {n} of {total}. Your approval covers only what is shown below.", {
            n: removed.length,
            total,
          })}
        </p>
      )}
    </fieldset>
  );
}
