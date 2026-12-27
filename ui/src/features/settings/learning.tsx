import type { ReviewTiming } from "@/contracts";
import { useAction, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Field, Select, Switch } from "@/kit";
import { useOwner } from "@/shell/role";

export function Learning() {
  const ws = useWorkspace();
  const owner = useOwner();
  const enabled = useHas("skills.set_learning");
  const timing = useHas("skills.set_review_timing");
  const change = useAction("skills.set_learning");
  if (!owner || !enabled) return null;
  const raw = (ws.settings as { learning?: unknown } | null)?.learning;
  const level = raw === true || raw === undefined ? "suggest" : raw === "manual" ? "manual" : "off";
  return (
    <div className="flex flex-col gap-3">
      <Field
        label={t("Learning from work")}
        hint={t("Applies to this workspace. Changing this leaves saved skills and memories in place.")}
      >
        <Select
          value={level}
          disabled={change.isPending}
          options={[
            { value: "off", label: t("Off") },
            { value: "manual", label: t("Only when I teach") },
            { value: "suggest", label: t("Suggest after work") },
          ]}
          onChange={(value) => {
            if (value === "off" || value === "manual" || value === "suggest")
              change.mutate({ level: value, expected: level });
          }}
        />
        <p className="text-sm text-fg2">
          {level === "off"
            ? t("No background reviews or teaching from replies.")
            : level === "manual"
              ? t("Use Teach a correction on a reply. No background reviews.")
              : t(
                  "Allow background reviews to let AI review completed work, save memories and suggest skills. You decide which skills to use.",
                )}
        </p>
      </Field>
      {timing && level === "suggest" && <ReviewWhen disabled={change.isPending} />}
    </div>
  );
}

function ReviewWhen({ disabled }: { disabled: boolean }) {
  const ws = useWorkspace();
  const change = useAction("skills.set_review_timing");
  const saved = (ws.settings as { review_timing?: ReviewTiming } | null)?.review_timing;
  const expected: ReviewTiming =
    saved == null
      ? { turns: 0, idle_minutes: 10, archive: false }
      : [0, 10, 20, 40].includes(saved.turns) &&
          [0, 10, 15, 30, 60].includes(saved.idle_minutes) &&
          typeof saved.archive === "boolean" &&
          Object.keys(saved).length === 3
        ? saved
        : { turns: 0, idle_minutes: 0, archive: false };
  const save = (patch: Partial<ReviewTiming>) =>
    change.mutate({ expected, timing: { ...expected, ...patch } });
  const busy = disabled || change.isPending;
  return (
    <>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("After this many replies")}>
          <Select
            value={String(expected.turns)}
            disabled={busy}
            options={[
              { value: "0", label: t("Off") },
              ...[10, 20, 40].map((n) => ({ value: String(n), label: t("{n} replies", { n }) })),
            ]}
            onChange={(value) => save({ turns: Number(value) })}
          />
        </Field>
        <Field label={t("After a quiet period")}>
          <Select
            value={String(expected.idle_minutes)}
            disabled={busy}
            options={[
              { value: "0", label: t("Off") },
              ...[10, 15, 30, 60].map((n) => ({ value: String(n), label: t("{n} minutes", { n }) })),
            ]}
            onChange={(value) => save({ idle_minutes: Number(value) })}
          />
        </Field>
      </div>
      <Switch
        checked={expected.archive}
        disabled={busy}
        onChange={(archive) => save({ archive })}
        label={t("Review when I archive a chat")}
      />
      <p className="text-sm text-fg2">
        {expected.archive || expected.turns || expected.idle_minutes
          ? t(
              "The first matching rule starts a review of your completed one-to-one replies. Changes apply from the next reply or archive.",
            )
          : t("No automatic reviews. Use Review for learning in a one-to-one chat.")}
      </p>
    </>
  );
}
