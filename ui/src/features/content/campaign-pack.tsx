import { useState } from "react";
import type { ContentProject, Pack } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Section } from "@/kit";
import { Download } from "./assets";

export function PackSection({
  carousel,
  p,
  approved,
  total,
  blocked,
}: {
  p: ContentProject;
  carousel: boolean;
  approved: string[];
  total: number;
  blocked: boolean;
}) {
  const [made, setMade] = useState<{ result: Pack; version: number; files: string[] }>();
  const pack = useAction("content.campaign_pack", {
    quiet: true,
    onSuccess: (result, input) =>
      setMade({ result, version: input.expected_version!, files: input.expected_render_ids! }),
  });
  const current =
    made &&
    made.version === p.version &&
    made.files.length === approved.length &&
    approved.every((id) => made.files.includes(id)) &&
    !blocked
      ? made.result
      : null;
  return (
    <Section
      title={carousel ? t("Carousel ZIP") : t("Campaign ZIP")}
      aside={
        <Button
          size="sm"
          kind={approved.length === total ? "primary" : "plain"}
          busy={pack.isPending}
          why={
            carousel && approved.length !== total
              ? t("Approve every slide before exporting this carousel.")
              : (blocked || !approved.length) && t("Approve a finished file first.")
          }
          onClick={() =>
            pack.mutate({ id: p.id, expected_version: p.version, expected_render_ids: approved })
          }
        >
          {t("Create ZIP")}
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <span className="font-medium">
          {t("{n} of {total} files ready for the ZIP", { n: approved.length, total })}
        </span>
        <p className="text-sm text-fg2">
          {carousel
            ? t(
                "The ZIP contains numbered slides, the shared caption, image descriptions and credits. Nothing is posted.",
              )
            : t(
                "The ZIP includes approved files, captions, calendar, credits and required disclosures. Nothing is posted.",
              )}
        </p>
        {current && (
          <div className="space-y-2 rounded-lg bg-inner p-3 text-sm wrap-anywhere" role="status">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p>{t("It is in the library as {name}.", { name: current.asset.name })}</p>
              <Download label={t("Download ZIP")} id={current.asset.id} name={current.asset.name} />
            </div>
            {!!current.included.length && <p>{t("In it: {list}", { list: current.included.join(", ") })}</p>}
            {!!current.skipped.length && (
              <p className="text-fg2">{t("Left out: {list}", { list: current.skipped.join("; ") })}</p>
            )}
          </div>
        )}
        {pack.error && <ErrorNote error={pack.error} />}
      </div>
    </Section>
  );
}
