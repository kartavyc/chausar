import type { CustomerBrief, CustomerSource } from "@/contracts";
import { useOp } from "@/engine";
import { WriteOffer } from "../money/offer";
import { t } from "@/i18n";
import { Dialog, Facts, Load, full } from "@/kit";
import { context } from "./brief-words";

/** Open the actual record in place. The general record panel also follows arbitrary links
 * and shows older versions, which can include a previous customer. Only show current facts
 * here. Even a URL is just text, never an instruction to fetch it. */
export function BriefSource({
  brief,
  source,
  close,
}: {
  brief: CustomerBrief;
  source: CustomerSource;
  close: () => void;
}) {
  const record = useOp("objects.get", { id: source.id });
  const zone = { timeZone: brief.timezone };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Source record")}
      about={context(source, brief.timezone).filter(Boolean).join(" · ")}
    >
      <Load query={record}>
        {(o) => {
          if (
            record.error ||
            o.archived ||
            o.merged_into ||
            o.version !== source.version ||
            o.id !== source.id
          )
            return <p role="alert">{t("The record changed or can’t be checked. Review the brief again.")}</p>;
          const text = (key: string) => (typeof o.fields[key] === "string" ? o.fields[key] : null);
          const about = o.fields.about;
          const parents = [brief.upcoming, ...brief.open, ...brief.recent].filter(
            (s) => s && Array.isArray(about) && about.includes(s.id),
          );
          const captured = o.fields.captured_at;
          const body = o.type === "note" ? text("body") : o.type === "opportunity" ? text("notes") : null;
          return (
            <div className="space-y-4 wrap-anywhere">
              <h3 className="font-semibold">
                <bdi>{o.title}</bdi>
              </h3>
              {o.type === "opportunity" && o.fields.customer === brief.customer_id && (
                <WriteOffer record={o} />
              )}
              {body && (
                <blockquote dir="auto" className="border-l-2 border-line pl-3 whitespace-pre-wrap">
                  {body}
                </blockquote>
              )}
              <Facts
                rows={[
                  [t("About"), parents.map((p) => p?.title).join(", ")],
                  [t("Location"), o.type === "appointment" && text("location")],
                  [t("Source link"), o.type === "evidence" && text("url")],
                  [
                    t("Captured"),
                    o.type === "evidence" &&
                      typeof captured === "number" &&
                      Number.isFinite(new Date(captured).getTime()) &&
                      full(captured, zone),
                  ],
                  [t("Added"), full(o.created_at, zone)],
                  [t("Last updated"), full(o.updated_at, zone)],
                  [t("Record ID"), o.id],
                ]}
              />
            </div>
          );
        }}
      </Load>
    </Dialog>
  );
}
