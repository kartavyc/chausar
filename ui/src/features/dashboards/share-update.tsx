import { useEffect, useState } from "react";
import type { Dashboard } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Waiting, full, toast, useNow } from "@/kit";
import { liveTables, privateTableNote } from "./records";

export function ShareUpdate({
  d,
  onClose,
  rollback = false,
}: {
  d: Dashboard;
  rollback?: boolean;
  onClose: () => void;
}) {
  const now = useNow();
  const [follow, setFollow] = useState(false);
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
  useEffect(() => preview({ id: d.id, ...(rollback && { rollback: true }) }), [preview, d.id, rollback]);
  const problem = update.error ?? error;
  const multiple = problem?.get("reason") === "multiple_links";
  const changed =
    (problem?.code === "conflict" && !(rollback && error)) ||
    (data &&
      (d.version > (data.current ?? data.version) ||
        !d.published ||
        (data.expires_at ?? null) !== (d.protected_until ?? null) ||
        (data.expires_at != null && data.expires_at <= now)));
  const busy = update.isPending;
  const consent = follow ? data?.follow_content : data?.content;
  const ready = data && !problem && !changed && !!consent && reviewed === consent;
  const again = () => {
    setReviewed(undefined);
    update.reset();
    setFollow(false);
    preview({ id: d.id, ...(rollback && { rollback: true }) });
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && onClose()}
      title={rollback ? t("Roll back the shared copy?") : t("Replace the copy at the same link?")}
      about={
        rollback
          ? t("Only the link changes. Your dashboard keeps its latest edits. Automatic updates stop.")
          : t("Review every page, including reports and rows pinned from chat.")
      }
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
                  if (ready && !busy)
                    update.mutate({
                      id: d.id,
                      content: consent,
                      ...(follow && { follow: true }),
                      ...(rollback && { rollback: true }),
                    });
                }}
              >
                {rollback
                  ? t("Roll back and pin")
                  : follow
                    ? t("Update and follow layout")
                    : t("Update shared copy")}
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
          {data.follow_content && !rollback && (
            <fieldset className="flex flex-col gap-2">
              <legend className="mb-1 font-medium">{t("After this update")}</legend>
              {([false, true] as const).map((on) => (
                <label key={String(on)} className="flex items-start gap-2">
                  <input
                    className="mt-1"
                    type="radio"
                    name="link-mode"
                    checked={on === follow}
                    disabled={busy}
                    onChange={() => {
                      setFollow(on);
                      setReviewed(undefined);
                    }}
                  />
                  <span>
                    {on ? t("Follow my layout changes") : t("Keep a fixed copy")}
                    <span className="block text-sm text-fg2">
                      {on
                        ? t(
                            "Only page order, card order and card widths you save here update the link. New words or figures need review.",
                          )
                        : t("Stop automatic updates. Later edits stay private.")}
                    </span>
                  </span>
                </label>
              ))}
              {follow && (
                <p className="text-sm text-fg2">
                  {t(
                    "Changes to sources, access or who edits the page pause updates. The link and passcode expire as planned.",
                  )}
                </p>
              )}
            </fieldset>
          )}
          <Checkbox
            label={t("I reviewed every page for these readers")}
            checked={!!consent && reviewed === consent}
            disabled={busy}
            onChange={(on) => setReviewed(on ? (consent ?? undefined) : undefined)}
          />
        </div>
      )}
    </Dialog>
  );
}
