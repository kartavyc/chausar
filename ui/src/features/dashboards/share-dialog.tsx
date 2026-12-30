import { hasReports, reportInput } from "./report-data";
import { liveTables, privateTableNote } from "./records";
import { useEffect, useState } from "react";
import { Check, Copy, LockKeyhole } from "lucide-react";
import type { Dashboard, LinkProtection, Published } from "@/contracts";
import { asError, useAction, useCall, useCurrentServer, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Waiting, full, toast } from "@/kit";
import { hasPins } from "./pinned";
import { useOwner } from "@/shell/role";

type Access = LinkProtection | "public";

function CopyRow({ label, value, action }: { label: string; value: string; action: string }) {
  const [state, setState] = useState<"ready" | "copied" | "manual">("ready");
  return (
    <div>
      <p className="mb-1 text-sm font-medium">{label}</p>
      <div className="flex items-center gap-2">
        <Input
          readOnly
          value={value}
          onFocus={(e) => e.currentTarget.select()}
          aria-label={label}
          className="min-w-0 flex-1 font-mono"
        />
        <Button
          icon={state === "copied" ? Check : Copy}
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(value);
              setState("copied");
              toast(t("{field} copied", { field: label }));
            } catch {
              setState("manual");
            }
          }}
        >
          {action}
        </Button>
      </div>
      {state === "manual" && (
        <p className="mt-1 text-sm" role="alert">
          {t("Select the text and copy it manually.")}
        </p>
      )}
    </div>
  );
}

/** Fetch one preview per explicit choice. The preview and its access rules stay fixed until the
 * owner chooses to look again. Keep the one-time credentials out of the query and mutation caches. */
export function ShareDialog({ d, onClose }: { d: Dashboard; onClose: () => void }) {
  const server = useCurrentServer();
  const owner = useOwner();
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname);
  const [access, setAccess] = useState<Access>(owner === false ? "public" : "week");
  const [result, setResult] = useState<Published | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError | null>(null);
  const call = useCall();
  const look = useAction("dashboards.publish_preview", { quiet: true });
  const preview = (value: Access) =>
    look.mutate({ ...reportInput(d.id), protection: value === "public" ? null : value });
  const review = (value: Access) => {
    setError(null);
    setAccess(value);
    preview(value);
  };
  useEffect(() => {
    preview(access);
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const changed = error?.code === "conflict" && Boolean(error.get("content"));
  const seen = look.data;
  // Older engines ignored unknown inputs. Never accept a plain-link preview for a protected link.
  const mismatch = seen && (seen.protection ?? "public") !== access;
  const publish = async () => {
    if (busy || look.isPending || mismatch || !seen || look.variables?.id !== d.id) return;
    setBusy(true);
    setError(null);
    try {
      // A settings change while reviewing cannot change the language or access of this copy.
      setResult(await call("dashboards.publish", { ...look.variables, content: seen.content }));
    } catch (e) {
      setError(asError(e));
    } finally {
      setBusy(false);
    }
  };
  const reach = local && (
    <p className="rounded-md bg-hover px-3 py-2 text-sm text-fg2">
      {t("This link works only on this computer. Download the page to share it elsewhere.")}
    </p>
  );

  if (result) {
    const link = server.url + result.path;
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        title={result.passcode ? t("Private link ready") : t("Link made")}
        about={
          result.passcode
            ? t("Copy both now. Send the passcode separately. You won’t see it again.")
            : t("This is the only time it is shown. Copy it now.")
        }
        actions={
          <>
            <Button asChild>
              <a href={link} target="_blank" rel="noopener noreferrer">
                {t("Open shared page")}
              </a>
            </Button>
            <Button kind="primary" onClick={onClose}>
              {t("Done")}
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-4">
          <CopyRow label={t("Link")} action={t("Copy link")} value={link} />
          {result.passcode && (
            <CopyRow label={t("Passcode")} action={t("Copy passcode")} value={result.passcode} />
          )}
          {result.expires_at && (
            <p className="flex items-center gap-2 text-sm text-fg2">
              <LockKeyhole size={15} className="shrink-0" />{" "}
              {t("Access ends {date}", { date: full(result.expires_at) })}
            </p>
          )}
          {reach}
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      title={t("Share this dashboard by link?")}
      about={t("Share a fixed copy. Changes you make later stay private.")}
      width="lg"
      actions={
        <>
          <Button kind="plain" disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          {changed ? (
            <Button kind="primary" busy={look.isPending} onClick={() => review(access)}>
              {t("Look again")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={busy}
              disabled={look.isPending || !seen || Boolean(mismatch) || look.variables?.id !== d.id}
              onClick={publish}
            >
              {t("Make a link")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {owner && (
          <Field label={t("Who can open it")}>
            <Select<Access>
              value={access}
              onChange={review}
              disabled={busy || look.isPending}
              options={[
                { value: "day", label: t("Link and passcode for 24 hours") },
                { value: "week", label: t("Link and passcode for 7 days") },
                { value: "month", label: t("Link and passcode for 30 days") },
                { value: "public", label: t("Anyone with the link until I close it") },
              ]}
            />
          </Field>
        )}
        {liveTables(d) && <p className="text-sm text-fg2">{privateTableNote()}</p>}
        {hasReports(d) && (
          <p className="text-sm text-fg2">
            {t(
              "This snapshot includes every report page. Updating or removing a report will not change existing copies.",
            )}
          </p>
        )}
        {hasPins(d) && (
          <p className="rounded-lg bg-bg p-3 text-sm">
            {t(
              "This copy includes all rows pinned from chat. Deleting a reply won’t change this copy. Stop sharing to close the link.",
            )}
          </p>
        )}
        {reach}
        {changed ? (
          <div role="alert" className="py-1">
            <p className="font-medium">{t("The numbers changed")}</p>
            <p className="mt-1 text-fg2">
              {t("They changed after you looked, so nothing was shared. Look again to see the new numbers.")}
            </p>
          </div>
        ) : look.error ? (
          <ErrorNote error={look.error} onRetry={() => review(access)} />
        ) : mismatch ? (
          <p role="alert">{t("Update the computer hosting Chausar to share with a passcode.")}</p>
        ) : !seen ? (
          <Waiting rows={3} />
        ) : (
          <>
            {error && <ErrorNote error={error} />}
            <p className="text-sm text-fg2">{t(seen.audience)}</p>
            <iframe
              title={t("The page as it will be shared")}
              sandbox=""
              srcDoc={seen.html}
              className="h-72 w-full rounded-md border border-line bg-white narrow:h-56"
            />
          </>
        )}
      </div>
    </Dialog>
  );
}
