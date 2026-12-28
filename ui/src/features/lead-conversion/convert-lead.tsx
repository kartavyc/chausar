import { useState } from "react";
import type { Object as Obj } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts } from "@/kit";
import { useMay, useOwner } from "@/shell/role";

export function ConvertLead({ lead }: { lead: Obj }) {
  const owner = useOwner();
  const available = useHas("objects.convert_lead");
  const may = useMay("objects.convert_lead");
  const links = useOp("objects.related", { id: lead.id }, { topics: ["objects"] });
  // A background refresh must never replace the details the owner is confirming.
  const [review, setReview] = useState<Obj | null>(null);
  const convert = useAction("objects.convert_lead", { quiet: true });
  if (!owner || !available || !may || lead.merged_into || !links.data || links.error) return null;
  if (links.data.some((link) => link.type === "customer" || link.rel === "converted_to")) {
    return <p className="text-sm text-mute">{t("Review the customer already linked below.")}</p>;
  }
  const action = t("Convert to customer");
  const close = () => {
    if (!convert.isPending) setReview(null);
  };
  return (
    <>
      <Button
        onClick={() => {
          convert.reset();
          setReview(lead);
        }}
      >
        {action}
      </Button>
      {review && (
        <Dialog
          open
          onOpenChange={(open) => !open && close()}
          title={t("Move to Converted?")}
          about={t(
            "Create an active customer with these details and link it to this lead. The lead keeps its source and company. Conversion is final.",
          )}
          actions={
            <>
              <Button disabled={convert.isPending} onClick={close}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                busy={convert.isPending}
                disabled={convert.error?.code === "conflict"}
                onClick={() =>
                  convert.mutate(
                    { id: review.id, version: review.version },
                    { onSuccess: () => setReview(null) },
                  )
                }
              >
                {action}
              </Button>
            </>
          }
        >
          <Facts
            rows={[
              [t("Name"), review.title],
              [t("Email"), String(review.fields.email ?? "")],
              [t("Phone"), String(review.fields.phone ?? "")],
              [t("Notes"), String(review.fields.notes ?? "")],
            ]}
          />
          {convert.error && <ErrorNote className="mt-3" error={convert.error} />}
        </Dialog>
      )}
    </>
  );
}
