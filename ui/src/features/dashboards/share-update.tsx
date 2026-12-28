import { useEffect, useState } from "react";
import type { Dashboard } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Waiting, full, toast, useNow } from "@/kit";
import { liveTables, privateTableNote } from "./records";

export function ShareUpdate({ d, onClose }: { d: Dashboard; onClose: () => void }) {
  const now = useNow();
  const [reviewed, setReviewed] = useState<string>();
  const { mutate: preview, data, error } = useAction("dashboards.update_link_preview", { quiet: true });
  const update = useAction("dashboards.update_link", {
    quiet: true,
    onSuccess: () => {
      toast(t("Shared copy updated"));
      onClose();
    },
  });
  // Fetch only on opening or explicit re-review. A background refresh cannot replace
  // the document behind a checked box.
  useEffect(() => preview({ id: d.id }), [preview, d.id]);
  const problem = update.error ?? error;
  const multiple = problem?.get("reason") === "multiple_links";
  const changed =
    problem?.code === "conflict" ||
    (data &&
      (d.version > data.version ||
        !d.published ||
        (data.expires_at ?? null) !== (d.protected_until ?? null) ||
        (data.expires_at != null && data.expires_at <= now)));
  const busy = update.isPending;
  const ready = data && !problem && !changed && reviewed === data.content;
  const again = () => {
    setReviewed(undefined);
    update.reset();
    preview({ id: d.id });
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && onClose()}
      title={t("Replace the copy at the same link?")}
      about={t("Review all pages, including reports and rows pinned from chat. Later edits stay private.")}
      width="lg"
      actions={
        <>
          <Button kind="plain" disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          {!multiple &&
            (changed || problem ? (
              <Button disabled={busy} onClick={again}>
                {t("Look again")}
              </Button>
            ) : (
              <Button
                kind="primary"
                busy={busy}
                disabled={!ready}
                onClick={() => {
                  if (ready && !busy) update.mutate({ id: d.id, content: data.content });
                }}
              >
                {t("Update shared copy")}
              </Button>
            ))}
        </>
      }
    >
      {multiple ? (
        <p role="alert">
          {t("Several links are open. Stop sharing and create one link to update a single copy.")}
        </p>
      ) : changed ? (
        <p role="alert">{t("The dashboard or link changed. Review the new copy before sharing.")}</p>
      ) : problem ? (
        <ErrorNote error={problem} />
      ) : !data ? (
        <Waiting rows={3} />
      ) : (
        <div className="flex flex-col gap-3">
          <p className="text-sm text-fg2">
            {t("Version {n} · Link created {date}", { n: data.version, date: full(data.created_at) })}
          </p>
          <p>
            {data.expires_at == null
              ? t("Anyone with this link can read the new copy until you stop sharing.")
              : t("Readers need the same link and passcode. Access ends {date}.", {
                  date: full(data.expires_at),
                })}
          </p>
          {liveTables(d) && <p className="text-sm text-fg2">{privateTableNote()}</p>}
          <iframe
            title={t("The page as it will be shared")}
            sandbox=""
            srcDoc={data.html}
            className="h-72 w-full rounded-md border border-line bg-white narrow:h-56"
          />
          <Checkbox
            label={t("I reviewed every page for these readers")}
            checked={reviewed === data.content}
            disabled={busy}
            onChange={(on) => setReviewed(on ? data.content : undefined)}
          />
        </div>
      )}
    </Dialog>
  );
}
