import type { ReactNode } from "react";
import { t } from "@/i18n";
import { Page, Segmented, Select } from "@/kit";
import { go, usePlace } from "@/shell/router";

const views = [
  ["/careers", "Today"],
  ["/careers/people", "People"],
  ["/careers/jobs", "Jobs"],
  ["/careers/messages", "Messages"],
  ["/careers/numbers", "Numbers"],
  ["/careers/terms", "Terms"],
  ["/careers/moving", "Moving over"],
] as const;

/** The views of the job-search service share a name and a line to move between them. */
export function Frame({
  actions,
  tools,
  width = "reading",
  up,
  title,
  children,
}: {
  actions?: ReactNode;
  tools?: ReactNode;
  width?: "reading" | "wide" | "full";
  up?: { to: string; label: string };
  title?: string;
  children: ReactNode;
}) {
  const { path } = usePlace();
  const here =
    views.find(([p]) => p === path)?.[0] ?? (path.startsWith("/careers/people") ? "/careers/people" : "");
  const options = views.map(([value, label]) => ({ value: value as string, label: t(label) }));
  return (
    <Page
      title={title ?? t("Job search")}
      width={width}
      actions={actions}
      up={up}
      tools={
        <>
          <Segmented
            label={t("View")}
            value={here}
            onChange={(to) => go(to)}
            options={options}
            className="narrow:hidden"
          />
          {/* Seven names do not fit side by side on a phone. */}
          <div className="hidden narrow:block">
            <Select label={t("View")} value={here} onChange={(to) => go(to)} options={options} />
          </div>
          {tools}
        </>
      }
    >
      {children}
    </Page>
  );
}
