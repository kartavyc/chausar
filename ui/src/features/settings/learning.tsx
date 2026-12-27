import { useAction, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";
import { useOwner } from "@/shell/role";

export function Learning() {
  const ws = useWorkspace();
  const owner = useOwner();
  const enabled = useHas("skills.set_learning");
  const change = useAction("skills.set_learning");
  if (!owner || !enabled) return null;
  const raw = (ws.settings as { learning?: unknown } | null)?.learning;
  const level = raw === true || raw === undefined ? "suggest" : raw === "manual" ? "manual" : "off";
  return (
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
                "AI may review completed work, save memories and suggest skills. You decide which skills to use. Reviews can use AI credits.",
              )}
      </p>
    </Field>
  );
}
