import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Load, toast } from "@/kit";
import { closePanel } from "@/shell/panel";
import { words } from "@/features/privacy/export-dialog";

/** Everything Chausar recognises as this person, shown before it is all removed for good. */
export function ForgetDialog({
  subject,
  name,
  onClose,
}: {
  subject: string;
  name: string;
  onClose: () => void;
}) {
  const seen = useOp("privacy.forget_preview", { subject });
  const [kept, setKept] = useState<{ what: string; why: string }[] | null>(null);
  const forget = useAction("privacy.forget", {
    onSuccess: (out) => {
      if (out.kept.length === 0) {
        toast(t("{name} has been forgotten", { name }));
        onClose();
        closePanel();
      } else setKept(out.kept);
    },
  });
  if (kept)
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && (onClose(), closePanel())}
        title={t("{name} has been forgotten", { name })}
        about={t("Some things were kept on purpose:")}
        actions={
          <Button kind="primary" onClick={() => (onClose(), closePanel())}>
            {t("Done")}
          </Button>
        }
      >
        <ul className="flex flex-col gap-3 text-sm">
          {kept.map((k) => (
            <li key={k.what}>
              <p className="font-medium text-pretty">{words(k.what)}</p>
              <p className="mt-0.5 text-fg2 text-pretty [overflow-wrap:anywhere]">{said(k.why)}</p>
            </li>
          ))}
        </ul>
      </Dialog>
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Forget {name}?", { name })}
      about={t(
        "Everything below is removed from Chausar, and they are never contacted again. This cannot be undone.",
      )}
      actions={
        <>
          <Button kind="plain" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="danger"
            busy={forget.isPending}
            why={!seen.data && t("Still finding everything about them")}
            onClick={() => forget.mutate({ subject })}
          >
            {t("Forget them")}
          </Button>
        </>
      }
    >
      <Load query={seen}>
        {(p) => {
          const files = (p as typeof p & { draft_files?: string[] }).draft_files ?? [];
          return (
            <div className="flex flex-col gap-4 text-sm">
              <section>
                <h3 className="mb-1 font-semibold">{t("Records")}</h3>
                <ul className="flex flex-col gap-1">
                  {p.records.map((r) => (
                    <li key={r.id}>{r.title ?? r.id}</li>
                  ))}
                </ul>
              </section>
              {files.length > 0 && (
                <section>
                  <h3 className="mb-1 font-semibold">{t("Draft previews and their earlier versions")}</h3>
                  <ul className="flex flex-col gap-1">
                    {files.map((path) => (
                      <li key={path}>{path}</li>
                    ))}
                  </ul>
                </section>
              )}
              {p.addresses.length > 0 && (
                <section>
                  <h3 className="mb-1 font-semibold">{t("Addresses and accounts")}</h3>
                  <ul className="flex flex-col gap-1">
                    {p.addresses.map((a) => (
                      <li key={a}>{a}</li>
                    ))}
                  </ul>
                </section>
              )}
              {p.stays.length > 0 && (
                <section>
                  <h3 className="mb-1 font-semibold">{t("What stays, and why")}</h3>
                  <ul className="flex flex-col gap-2">
                    {p.stays.map((k) => (
                      <li key={k.what}>
                        <p className="text-pretty">{words(k.what)}</p>
                        <p className="mt-0.5 text-fg2 text-pretty [overflow-wrap:anywhere]">{said(k.why)}</p>
                      </li>
                    ))}
                  </ul>
                </section>
              )}
              {p.copies.length > 0 && (
                <p className="text-mute">
                  {t("Also {count} copies shown elsewhere in Chausar, such as sequences and consents.", {
                    count: p.copies.length,
                  })}
                </p>
              )}
            </div>
          );
        }}
      </Load>
    </Dialog>
  );
}
