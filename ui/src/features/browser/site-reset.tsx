import { Eraser } from "lucide-react";
import type { Profile, SiteResetTarget, Tab } from "@/contracts";
import { useAction, useHasAll } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, toast } from "@/kit";
import { useOwner } from "@/shell/role";

export function SiteReset({ tab, profile, label }: { tab: Tab; profile: Profile; label: string }) {
  const owner = useOwner();
  const available = useHasAll(["browser.site_reset_review", "browser.site_reset"]);
  if (!owner || !available || profile.kind === "system" || profile.id !== tab.profile_id) return null;
  let url: URL;
  try {
    url = new URL(tab.url);
  } catch {
    return null;
  }
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) return null;
  const target = { tab: tab.id, profile_id: profile.id, profile_name: profile.name, origin: url.origin };
  // A stale response cannot reopen a review on a different tab or after a profile change.
  return <ResetButton key={JSON.stringify([target, label])} target={target} label={label} />;
}

function ResetButton({ target, label }: { target: SiteResetTarget; label: string }) {
  const review = useAction("browser.site_reset_review");
  const clear = useAction("browser.site_reset", {
    onSuccess: (result) =>
      toast(
        result.incomplete_refresh || !result.reloaded
          ? t("Site data cleared. Check any tabs that did not reload.")
          : t("Site data cleared"),
      ),
  });
  const reviewed = review.data;
  return (
    <>
      <IconButton
        icon={Eraser}
        label={t("Clear site data")}
        aria-haspopup="dialog"
        disabled={review.isPending || clear.isPending}
        onClick={() => review.mutate(target)}
      />
      {reviewed && (
        <Dialog
          open
          title={t("Clear site data?")}
          onOpenChange={(open) => !open && review.reset()}
          actions={
            <>
              <Button onClick={() => review.reset()}>{t("Cancel")}</Button>
              <Button
                kind="danger"
                onClick={() => {
                  review.reset();
                  clear.mutate({ review: reviewed, confirmed: true });
                }}
              >
                {t("Clear site data")}
              </Button>
            </>
          }
        >
          <div className="space-y-3 text-sm">
            <div className="break-all font-medium">
              <bdi dir="ltr">{reviewed.target.origin}</bdi>
              <div className="text-fg2">
                {t("Browser profile")} · <bdi>{label}</bdi> ·{" "}
                <bdi dir="ltr">{reviewed.target.profile_id}</bdi>
              </div>
            </div>
            <p>
              {t(
                "This deletes saved data for this address and reloads its tabs in this profile. Unsaved work may be lost. You cannot undo this.",
              )}
            </p>
            <p>
              {t(
                "Cookies for this host are cleared across all ports, both HTTP and HTTPS. This may sign you out. Cookies shared with subdomains or kept separately for other sites stay.",
              )}
            </p>
          </div>
        </Dialog>
      )}
    </>
  );
}
