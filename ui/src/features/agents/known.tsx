import { t } from "@/i18n";
import { Page } from "@/kit";
import { KnownByAll } from "./memory";

/** What every agent of this workspace knows, and who may use each thing. */
export default function Known() {
  return (
    <Page title={t("What your agents know")} up={{ to: "/agents", label: t("Agents") }}>
      <KnownByAll />
    </Page>
  );
}
