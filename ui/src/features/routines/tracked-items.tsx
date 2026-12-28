import { X } from "lucide-react";
import type { OnlyIf, RoutineCheck } from "@/contracts";
import { AddRow, Part, Rules } from "@/features/workflows/rows";
import { t } from "@/i18n";
import { Button, Field, IconButton, Input, Select } from "@/kit";

export function trackingProblem(check: RoutineCheck | null, once: boolean) {
  if (!check?.track?.length) return;
  const track = check.track;
  if (once) return t("Choose a repeating schedule to track items.");
  const paths = [...track, ...(check.where ?? []).map((rule) => rule.field)];
  if (
    paths.some(
      (path) =>
        Array.from(path).length > 100 ||
        /\p{Cc}/u.test(path) ||
        path.split(".").some((key) => !key.trim() || key !== key.trim()),
    )
  )
    return t("Enter a field name of up to 100 characters for each item check.");
  if (track.length > 5 || new Set(track).size !== track.length)
    return t("Use one ID and up to 4 different fields.");
}

export function PollingCondition({
  check,
  onChange,
}: {
  check: RoutineCheck;
  onChange: (check: RoutineCheck) => void;
}) {
  const track = check.track ?? [];
  const where = check.where ?? [];
  const tracked = track.length > 0;
  return (
    <>
      <Field label={t("Go on if")}>
        <Select<OnlyIf | "tracked">
          value={tracked ? "tracked" : (check.only_if ?? "changed")}
          onChange={(mode) => {
            if (mode === "tracked") {
              if (!tracked)
                onChange({ ...check, track: ["id"], only_if: where.length ? "matches" : "changed" });
            } else if (tracked) {
              onChange({ ...check, only_if: mode, track: undefined, where: undefined });
            } else {
              onChange({ ...check, only_if: mode });
            }
          }}
          options={[
            { value: "changed", label: t("It is different from last time") },
            { value: "tracked", label: t("An item is new or updated") },
            { value: "not_empty", label: t("There is anything at all") },
            ...(!tracked && where.length
              ? [{ value: "matches" as const, label: t("It matches what was set up") }]
              : []),
          ]}
        />
      </Field>
      {tracked && (
        <>
          <Field
            label={t("Item ID field")}
            hint={t("The first check records the items. Later checks ignore removals and changes in order.")}
          >
            <Input
              value={track[0]}
              spellCheck={false}
              placeholder="id"
              onChange={(e) => onChange({ ...check, track: track.with(0, e.target.value) })}
            />
          </Field>
          <Part
            title={t("Fields to compare")}
            hint={t(
              "Leave this empty for new items only. For updates, add up to 4 fields such as state or fields.status.",
            )}
          >
            {track.slice(1).map((path, i) => (
              <div key={i} className="flex items-center gap-2">
                <Input
                  aria-label={t("Field to compare {number}", { number: i + 1 })}
                  value={path}
                  spellCheck={false}
                  onChange={(e) => onChange({ ...check, track: track.with(i + 1, e.target.value) })}
                />
                <IconButton
                  label={t("Remove field {number}", { number: i + 1 })}
                  icon={X}
                  size="sm"
                  onClick={() => onChange({ ...check, track: track.filter((_, n) => n !== i + 1) })}
                />
              </div>
            ))}
            {track.length < 5 && (
              <AddRow onClick={() => onChange({ ...check, track: [...track, ""] })}>
                {t("Add a field to compare")}
              </AddRow>
            )}
          </Part>
          <Part
            title={t("Item conditions")}
            hint={t(
              "The same new or updated item must pass every check. Each scheduled check remembers all items.",
            )}
          >
            <Rules
              what={t("Field")}
              rules={where.map((w) => ({ value: w.field, op: w.op, to: w.value }))}
              onChange={(rules) =>
                onChange({
                  ...check,
                  only_if: "matches",
                  where: rules.map((r) => ({ field: String(r.value ?? ""), op: r.op, value: r.to })),
                })
              }
            />
            {where.length > 0 && (
              <Button
                size="sm"
                kind="ghost"
                className="self-start"
                onClick={() => onChange({ ...check, only_if: "changed", where: undefined })}
              >
                {t("Clear item conditions")}
              </Button>
            )}
          </Part>
        </>
      )}
    </>
  );
}
