import { useLayoutEffect, useRef, useState } from "react";
import { asError, useCall, useWorkspace, type Output } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { closePanel } from "@/shell/panel";
import { useRefreshCatalog } from "./updates";
import { ours } from "./catalog-hi";
import type { Detail, Installed } from "./words";

export type Removal = {
  copy: Installed;
  stays: string;
  source: string;
  builtIn: boolean;
  opener: HTMLButtonElement;
};

// The listing can already describe an update. Review the installed copy and
// its dependencies, and never follow a replacement with the same package id.
export function RemovePackage({ review, d, close }: { review: Removal; d: Detail; close: () => void }) {
  const ws = useWorkspace();
  const call = useCall();
  const refresh = useRefreshCatalog();
  const { copy, stays, source, builtIn } = review;
  const revision = copy.removal?.revision;
  const [receipt, setReceipt] = useState<Output<"market.remove">>();
  const [failure, fail] = useState<ReturnType<typeof asError>>();
  const [busy, setBusy] = useState(false);
  const [changed, markChanged] = useState(false);
  const stale =
    changed ||
    d.installed?.installation !== copy.installation ||
    d.installed.version !== copy.version ||
    d.id !== copy.id ||
    d.kind !== copy.kind ||
    d.source.id !== source ||
    d.stays !== stays;
  const pending = useRef<AbortController>(null);
  useLayoutEffect(() => () => pending.current?.abort(), [call, stale]);

  async function remove() {
    if (!revision || pending.current || stale || receipt || failure) return;
    const active = new AbortController();
    pending.current = active;
    setBusy(true);
    const input = { installation: copy.installation };
    let submitted = false;
    try {
      const current = await call("market.installation", input, active.signal);
      if (active.signal.aborted) return;
      // Never substitute the latest revision for the one shown in this dialog.
      if (current.installation !== copy.installation || current.removal?.revision !== revision) {
        markChanged(true);
        refresh();
        return;
      }
      submitted = true;
      setReceipt(await call("market.remove", { ...input, expected_revision: revision }));
    } catch (e) {
      if (!submitted && active.signal.aborted) return;
      const error = asError(e);
      if (
        (!submitted && error.code === "not_found") ||
        (error.code === "conflict" && error.get("conflict") === "stale_removal")
      )
        markChanged(true);
      else fail(error);
      refresh();
    } finally {
      pending.current = null;
      setBusy(false);
    }
  }

  const name = ours(builtIn, copy.title);
  const kept = receipt?.kept ?? copy.removal?.kept ?? copy.with;
  const finish = () => {
    if (busy) return;
    close();
    if (receipt) closePanel();
  };
  return (
    <Dialog
      open
      returnTo={{ current: review.opener }}
      title={receipt ? t("Removed {title}", { title: name }) : t("Remove {title}?", { title: name })}
      onOpenChange={(open) => !open && finish()}
      actions={
        <>
          <Button disabled={busy} onClick={finish}>
            {receipt || stale || failure || !revision ? t("Done") : t("Cancel")}
          </Button>
          {revision && !receipt && !failure && (!stale || busy) && (
            <Button kind="danger" busy={busy} onClick={() => void remove()}>
              {t("Remove")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        <p className="text-sm text-fg2">
          {t("Workspace · {name}", { name: ws.name })} · {t("Version {version}", { version: copy.version })}
        </p>
        {failure ? (
          <ErrorNote error={failure} />
        ) : !revision ? (
          <p role="alert">
            {t("Chausar can’t verify what would be removed. Close and reopen this package.")}
          </p>
        ) : !busy && stale && !receipt ? (
          <p role="alert">{t("This installation changed. Close and review it again.")}</p>
        ) : (
          <>
            <p>{ours(true, receipt?.stays ?? copy.removal?.stays ?? stays)}</p>
            {kept.length > 0 && (
              <p>{t("These packages stay installed · {names}", { names: kept.join(", ") })}</p>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
