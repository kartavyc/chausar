import { useState } from "react";
import { useTabProfiles } from "@/features/browser/profile-label";
import { SavedSignins, BrowserContacts } from "@/features/browser/saved-signins";
import { t } from "@/i18n";
import { Field, Load, Section, Select } from "@/kit";
import { Link } from "@/shell/router";

export function BrowserVault() {
  const profiles = useTabProfiles();
  const [id, choose] = useState("");
  const selected = profiles.get(id);
  return (
    <Section title={t("Saved sign-ins and contacts")}>
      <Load query={profiles.query}>
        {(all) => {
          const options = all
            .filter((p) => p.kind !== "system")
            .map((p) => ({
              value: p.id,
              label: profiles.label(p.id),
            }));
          return (
            <div className="grid gap-4">
              {options.length ? (
                <Field label={t("Browser profile")}>
                  <Select value={selected?.id ?? ""} options={options} onChange={choose} />
                </Field>
              ) : (
                <p>{t("No profiles yet")}</p>
              )}
              {selected && selected.kind !== "system" && (
                <>
                  <SavedSignins profile={selected} />
                  <BrowserContacts profile={selected} />
                </>
              )}
              <Link className="text-accent-text hover:underline" to="/settings/browser">
                {t("Browser profiles")}
              </Link>
            </div>
          );
        }}
      </Load>
    </Section>
  );
}
