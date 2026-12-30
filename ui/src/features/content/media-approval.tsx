import type { GenKind, GenerationSpend } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox } from "@/kit";

const kinds = ["image", "video", "voice", "3d"] as const satisfies readonly GenKind[];

function name(kind: GenKind) {
  switch (kind) {
    case "image":
      return t("Pictures");
    case "video":
      return t("Videos");
    case "voice":
      return t("Speech");
    case "3d":
      return t("3D models");
  }
}

export function needsReview(report: GenerationSpend | undefined, kind: GenKind) {
  return report?.always_ask || report?.ask_kinds?.includes(kind);
}

export function approvalSummary(all: boolean, selected?: GenKind[]) {
  if (all || kinds.every((kind) => selected?.includes(kind)))
    return t("The owner must approve each paid media request from an agent or workflow.");
  if (selected?.length)
    return t("Agents and workflows always need owner approval for these paid orders · {types}", {
      types: kinds
        .filter((kind) => selected.includes(kind))
        .map(name)
        .join(", "),
    });
  return t(
    "The usual approval rules apply. Agents and workflows need approval unless a saved permission covers the request.",
  );
}

export function ApprovalChoices({
  all,
  setAll,
  selected,
  setSelected,
  disabled,
}: {
  all: boolean;
  setAll: (value: boolean) => void;
  selected?: GenKind[];
  setSelected: (value: GenKind[]) => void;
  disabled: boolean;
}) {
  return (
    <fieldset className="mt-4 space-y-2 border-t border-line pt-4 text-sm">
      <Checkbox
        checked={all}
        onChange={setAll}
        disabled={disabled}
        label={t("Always ask before agents or workflows order paid media")}
      />
      {selected && !all && (
        <div className="grid grid-cols-2 gap-3 py-1">
          <p className="col-span-2 text-fg2">{t("Choose which paid orders always need approval.")}</p>
          {kinds.map((kind) => (
            <Checkbox
              key={kind}
              checked={selected.includes(kind)}
              disabled={disabled}
              label={name(kind)}
              onChange={(on) => setSelected(kinds.filter((k) => (k === kind ? on : selected.includes(k))))}
            />
          ))}
        </div>
      )}
      <p aria-live="polite">{approvalSummary(all, selected)}</p>
      {(all || !!selected?.length) && (
        <p className="text-fg2">
          {t(
            "These orders need approval even with a saved permission. Unapproved orders still in the queue will stop. Orders already sent may still cost money.",
          )}
        </p>
      )}
      <p className="text-fg2">
        {t(
          "Other rules and limits still apply. Without a price, agents and workflows always need approval. You confirm your own orders directly.",
        )}
      </p>
    </fieldset>
  );
}
