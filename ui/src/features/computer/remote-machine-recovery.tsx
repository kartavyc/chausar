import { useState } from "react";
import { useAction } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";

export const recoveryOps = ["computer.machine_recovery_preview", "computer.machine_recover"] as const;

export function RecoveryControl({
  id,
  name,
  disabled,
  refresh,
}: {
  id: string;
  name: string;
  disabled: boolean;
  refresh: () => void;
}) {
  const [open, setOpen] = useState(false);
  const preview = useAction(recoveryOps[0], { quiet: true });
  const recover = useAction(recoveryOps[1], {
    quiet: true,
    onSuccess: () => {
      setOpen(false);
      refresh();
    },
  });
  const review = preview.data;
  const savedAt = review?.snapshot_saved_at;
  const canRestore = review?.restore_supported && !review.disk_present && savedAt != null;
  const error = preview.error ?? recover.error;

  function check() {
    recover.reset();
    preview.mutate({ id });
  }

  return (
    <>
      <Button
        size="sm"
        disabled={disabled}
        onClick={() => {
          setOpen(true);
          check();
        }}
      >
        {t("Recover")}
      </Button>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!recover.isPending) setOpen(next);
        }}
        title={t("Recover remote computer")}
        about={name}
        actions={
          <>
            <Button disabled={recover.isPending} onClick={() => setOpen(false)}>
              {t("Close")}
            </Button>
            {error && (
              <Button disabled={preview.isPending} onClick={check}>
                {t("Check again")}
              </Button>
            )}
            {!error && review && (review.can_repair || canRestore) && (
              <Button
                kind="primary"
                disabled={disabled || recover.isPending || preview.isPending}
                onClick={() =>
                  recover.mutate({
                    id,
                    review_id: review.review_id,
                    action: review.can_repair ? "repair" : "restore",
                  })
                }
              >
                {review.can_repair ? t("Repair computer") : t("Restore saved disk")}
              </Button>
            )}
          </>
        }
      >
        <div className="space-y-3 text-sm text-fg2">
          {preview.isPending && <p role="status">{t("Checking this computer and its saved disk…")}</p>}
          {error && <ErrorNote error={error} />}
          {review?.can_repair && (
            <p>
              {t(
                "Repair restarts this computer with its original disk. It can interrupt work and incur compute charges.",
              )}
            </p>
          )}
          {savedAt != null && (
            <p>
              {t("Last disk snapshot saved {date}", { date: new Date(savedAt).toLocaleString(locale()) })}
            </p>
          )}
          {review?.disk_present && !review.can_repair && (
            <p>
              {t(
                "Repair is unavailable. The computer still has a disk, so restore is blocked to protect its files.",
              )}
            </p>
          )}
          {review &&
            !review.disk_present &&
            (canRestore ? (
              <p>
                {t(
                  "Restore brings back files from this snapshot and leaves the computer stopped. Any changes made after the snapshot will be missing.",
                )}
              </p>
            ) : (
              <p>{t("The original disk is missing and there is no saved disk available to restore.")}</p>
            ))}
        </div>
      </Dialog>
    </>
  );
}
