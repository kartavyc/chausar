import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Field, Load, Select } from "@/kit";
import { SettingTarget } from "./target";

const key = "browser.language";

export function BrowserLanguage() {
  const supported = useHasAll(["settings.get", "settings.set"]);
  const query = useOp("settings.get", { key }, { enabled: supported });
  const save = useAction("settings.set");
  if (!supported) return null;
  return (
    <SettingTarget className="mb-6" name="browser-language">
      <Load query={query}>
        {(value) => (
          <Field
            label={t("Chausar browser language")}
            hint={t(
              "Applies across workspaces the next time each Chausar browser starts. Websites and Chrome menus use this language where available.",
            )}
          >
            <Select
              value={value === "hi" || value === "en" ? value : "system"}
              options={[
                { value: "system", label: t("Same as computer") },
                { value: "en", label: "English" },
                { value: "hi", label: "हिन्दी" },
              ]}
              disabled={save.isPending || query.isFetching}
              onChange={(value) => save.mutate({ key, value }, { onSettled: () => query.refetch() })}
            />
          </Field>
        )}
      </Load>
    </SettingTarget>
  );
}
