import { useState } from "react";
import type { Dashboard } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, full, toast, useNow } from "@/kit";
import { ShareUpdate } from "./share-update";

/** The last committed copy is independent of whether today's sources still load. */
export function SharedCopy({ d }: { d: Dashboard }) {
  const now = useNow();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const available = useHasAll([
    "dashboards.link_status",
    "dashboards.pin_link",
    "dashboards.update_link_preview",
    "dashboards.update_link",
  ]);
  const enabled =
    available && !me.error && me.data?.host_owner === true && !!d.protected_until && d.protected_until > now;
  const status = useOp(
    "dashboards.link_status",
    { id: d.id },
    {
      enabled,
      topics: ["receipts", "workspaces", "holds", "account"],
      every: 30_000,
    },
  );
  const [review, setReview] = useState<"current" | "previous">();
  const pin = useAction("dashboards.pin_link", {
    quiet: true,
    onSuccess: () => {
      toast(t("This link now keeps a fixed copy."));
      void status.refetch();
    },
  });
  if (!enabled) return null;
  const info = status.data;
  if (status.error) return <ErrorNote error={status.error} onRetry={() => void status.refetch()} />;
  if (!info || info.expires_at !== d.protected_until) return null;
  const fixed = info.mode === "fixed";
  const paused = info.mode === "paused";
  return (
    <section
      aria-label={t("Protected link")}
      className="mb-4 flex flex-col gap-2 rounded-md border border-line p-3 text-sm"
    >
      <div role="status">
        <p className="font-medium">
          {fixed ? t("Fixed copy") : paused ? t("Updates paused") : t("Following your layout changes")}
          {" · "}
          {info.published_version != null && info.published_at != null
            ? t("Shared version {n} on {date}", { n: info.published_version, date: full(info.published_at) })
            : t("Shared version unknown")}
        </p>
        <p className="text-fg2">
          {paused
            ? t("The last shared copy stays in place. Review every page before resuming updates.")
            : fixed
              ? t("Later edits stay private. You can choose automatic layout updates after review.")
              : t(
                  "Only page order, card order and card widths you save here update the link. New words or figures need review.",
                )}
        </p>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={pin.isPending} onClick={() => setReview("current")}>
          {t("Review sharing")}
        </Button>
        {!fixed && (
          <Button
            size="sm"
            busy={pin.isPending}
            onClick={() => pin.mutate({ id: d.id, revision: info.revision })}
          >
            {t("Stop updates and pin this copy")}
          </Button>
        )}
        {info.previous_version != null && (
          <Button size="sm" disabled={pin.isPending} onClick={() => setReview("previous")}>
            {t("Review rollback to version {n}", { n: info.previous_version })}
          </Button>
        )}
      </div>
      {pin.error && (
        <ErrorNote
          error={pin.error}
          onRetry={() => {
            pin.reset();
            void status.refetch();
          }}
        />
      )}
      {review && (
        <ShareUpdate
          d={d}
          rollback={review === "previous"}
          onClose={() => {
            setReview(undefined);
            void status.refetch();
          }}
        />
      )}
    </section>
  );
}
