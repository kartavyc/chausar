import type { ReactNode } from "react";
import { t } from "@/i18n";
import { Page, Segmented, Select } from "@/kit";
import { go, usePlace } from "@/shell/router";

const views = [
  ["/outreach", "To approve"],
  ["/outreach/sequences", "Sequences"],
  ["/outreach/do-not-contact", "Do not contact"],
  ["/outreach/consent", "Consent"],
  ["/outreach/sending", "Sending settings"],
] as const;

/** The five views of outreach share a name and a line to move between them. */
export function Frame({
  actions,
  tools,
  width = "reading",
  children,
}: {
  actions?: ReactNode;
  tools?: ReactNode;
  width?: "reading" | "wide" | "full";
  children: ReactNode;
}) {
  const { path } = usePlace();
  const options = views.map(([value, label]) => ({ value: value as string, label: t(label) }));
  return (
    <Page
      title={t("Outreach")}
      width={width}
      actions={actions}
      tools={
        <>
          <Segmented
            label={t("View")}
            value={path}
            onChange={(to) => go(to)}
            options={options}
            className="narrow:hidden"
          />
          {/* Five names do not fit side by side on a phone. */}
          <div className="hidden narrow:block">
            <Select label={t("View")} value={path} onChange={(to) => go(to)} options={options} />
          </div>
          {tools}
        </>
      }
    >
      {children}
    </Page>
  );
}
