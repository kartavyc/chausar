/** An old link can only open today's file. A pinned entry never falls back to it. */
import { lazy, Suspense, useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";

const AttachmentPreview = lazy(() => import("../chat/apps").then((m) => ({ default: m.AttachmentPreview })));

export function FileProof({ id, version }: { id: string; version?: number | null }) {
  const [open, set] = useState(false);
  const available = useHas("files.preview");
  if (!available) return null;
  if (version == null)
    return (
      <Button size="sm" className="whitespace-normal" kind="ghost" onClick={() => openPanel("file", id)}>
        {t("Open latest file · original version unknown")}
      </Button>
    );
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => set(true)}>
        {t("Open file version {n}", { n: version })}
      </Button>
      {open && <Pinned id={id} version={version} close={() => set(false)} />}
    </>
  );
}

function Pinned({ id, version, close }: { id: string; version: number; close: () => void }) {
  const ws = useWorkspace();
  // AttachmentPreview uses this same workspace-scoped read for text and tables,
  // and requests media and downloads by the explicit version, never the current one.
  const preview = useOp("files.preview", { id, version });
  const f = preview.data?.file;
  const label = t("Version {n}", { n: version });
  const pending = (
    <Dialog
      open
      title={label}
      onOpenChange={(v) => {
        if (!v) close();
      }}
    >
      <Waiting />
    </Dialog>
  );
  if (preview.isPending) return pending;
  if (
    preview.error ||
    !f ||
    f.id !== id ||
    f.workspace_id !== ws.id ||
    f.state !== "live" ||
    version < 1 ||
    version > f.version
  )
    return (
      <Dialog
        open
        title={label}
        onOpenChange={(v) => {
          if (!v) close();
        }}
      >
        <p role="alert">{t("This version is unavailable.")}</p>
      </Dialog>
    );
  return (
    <Suspense fallback={pending}>
      <AttachmentPreview
        file={{ type: "file", file_id: id, version, name: f.name, mime: f.mime, size: f.size }}
        close={close}
        about={label}
      />
    </Suspense>
  );
}
