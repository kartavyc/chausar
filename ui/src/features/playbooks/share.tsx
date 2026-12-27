import { useEffect, useState } from "react";
import { Download } from "lucide-react";
import type { MarketExportLook } from "@/contracts";
import { useAction, useCall, asError } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Waiting, bytes } from "@/kit";
import { useOwner, useCan } from "@/shell/role";
import { save } from "@/features/market/package-panel";

export function ExportBook({ installation }: { installation: string }) {
  const [open, show] = useState(false);
  const owner = useOwner();
  const can = useCan();
  if (!owner || !can("market.export_look") || !can("market.export")) return null;
  return (
    <>
      <Button icon={Download} onClick={() => show(true)}>
        {t("Download playbook")}
      </Button>
      {open && <Review key={installation} installation={installation} close={() => show(false)} />}
    </>
  );
}

function Review({ installation, close }: { installation: string; close: () => void }) {
  const call = useCall();
  const [look, set] = useState<MarketExportLook>();
  const [error, fail] = useState<unknown>();
  const [confirmed, confirm] = useState<string[]>([]);
  const [revision, refresh] = useState(0);
  const write = useAction("market.export", {
    quiet: true,
    onSuccess: (file) => {
      save(file.filename, file.text);
      close();
    },
  });
  // Never retain review lines in the shared query cache, even for a cancelled export.
  useEffect(() => {
    const ctl = new AbortController();
    call("market.export_look", { installation, not_about: confirmed }, ctl.signal).then(
      (v) => {
        if (!ctl.signal.aborted) set(v);
      },
      (e) => {
        if (!ctl.signal.aborted) fail(e);
      },
    );
    return () => ctl.abort();
  }, [call, installation, confirmed, revision]);
  function reread() {
    set(undefined);
    fail(undefined);
    write.reset();
    confirm([]);
    refresh((n) => n + 1);
  }
  return (
    <Dialog
      open
      title={t("Check your download")}
      onOpenChange={(o) => {
        if (!o && !write.isPending) close();
      }}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={close} disabled={write.isPending}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={write.isPending}
            disabled={!look || look.blocked}
            onClick={() =>
              look &&
              !look.blocked &&
              write.mutate({ installation, seen: look.fingerprint, not_about: confirmed })
            }
          >
            {t("Save as a file")}
          </Button>
        </>
      }
    >
      {error ? (
        <ErrorNote error={asError(error)} onRetry={reread} />
      ) : !look ? (
        <Waiting />
      ) : (
        <div className="space-y-4 break-words">
          <div>
            <h3 className="font-medium">{look.filename}</h3>
            <p className="text-sm text-fg2">
              {t(
                "Check changed lines for names or private details before sharing. Import this file in Playbooks to review it in another workspace.",
              )}
            </p>
          </div>
          {look.findings.map((f, i) => (
            <div key={i} className="rounded-lg border border-line p-3 text-sm">
              <p className="font-medium">
                {f.path} {f.place}
              </p>
              <p>{said(f.text)}</p>
              {f.kind === "maybe" && f.id && (
                <Checkbox
                  label={t("I checked this line. It contains no personal information.")}
                  checked={confirmed.includes(f.id)}
                  onChange={(on) => {
                    set(undefined);
                    confirm(on ? [...confirmed, f.id!] : confirmed.filter((id) => id !== f.id));
                  }}
                />
              )}
            </div>
          ))}
          {look.blocked && <p role="alert">{t("Resolve the flagged lines before downloading.")}</p>}
          {look.changed.map((c) => (
            <details key={c.path} open>
              <summary className="cursor-pointer font-medium">{c.what}</summary>
              <pre className="mt-2 whitespace-pre-wrap break-all rounded-lg bg-inner p-3 text-xs">
                {c.lines.join("\n")}
              </pre>
              {c.shortened && (
                <p>{t("Some lines are shortened here. Review the original before sharing.")}</p>
              )}
            </details>
          ))}
          <details>
            <summary className="cursor-pointer">
              {t("Included files")} ({look.files.length})
            </summary>
            {look.files.map((f) => (
              <p key={f.path} className="mt-1 text-sm">
                {f.path} · {bytes(f.bytes)}
              </p>
            ))}
          </details>
          <details>
            <summary className="cursor-pointer">{t("What stays here")}</summary>
            {look.left_out.map((s, i) => (
              <p className="mt-2 text-sm" key={i}>
                {said(s)}
              </p>
            ))}
          </details>
        </div>
      )}
      {write.error && <ErrorNote error={write.error} onRetry={reread} />}
    </Dialog>
  );
}
