import { useRef, useState } from "react";
import { useAction } from "@/engine";
import { useFiles } from "@/engine/files";
import { t, tn } from "@/i18n";
import { Button, Dialog, Field, Input, toast, toastError } from "@/kit";

const stem = (n: string) => n.replace(/\.zip$/i, "");
const join = (a: string, b: string) => (a ? `${a}/${b}` : b);

/** A folder as one zip: kept in Exports and handed to this computer. */
export function useSaveAsZip() {
  const exp = useAction("files.export");
  const files = useFiles();
  return (folder: string) =>
    exp.mutate(
      { path: folder || null },
      {
        onSuccess: (f) => {
          void files.save(f.id, f.name);
          toast(t("Saved as {name}. A copy is in Exports.", { name: f.name }));
        },
      },
    );
}

/** Unpack a zip: one already in Files, or one picked from this computer. Names that clash get a new version. */
export function Unpack({
  folder,
  zip,
  close,
}: {
  folder: string;
  zip?: { id: string; name: string };
  close: () => void;
}) {
  const files = useFiles();
  const input = useRef<HTMLInputElement>(null);
  const [picked, setPicked] = useState<File | null>(null);
  const label = zip?.name ?? picked?.name ?? "";
  const [into, setInto] = useState<string | null>(null);
  const target = into ?? join(folder, stem(label) || "Unpacked");
  const unpack = useAction("files.import");
  const [busy, setBusy] = useState(false);
  async function go() {
    setBusy(true);
    try {
      const id = zip?.id ?? (await files.upload(picked!, "Uploads")).id;
      unpack.mutate(
        { id, into: target },
        {
          onSuccess: (r) => {
            toast({
              title: tn(r.files.length, "Unpacked 1 file", "Unpacked {n} files"),
              about: r.skipped.length
                ? t("{n} left out: {why}", { n: r.skipped.length, why: r.skipped[0] ?? "" })
                : undefined,
            });
            close();
          },
        },
      );
    } catch (e) {
      toastError(e as Error & { recovery?: string });
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Unpack a zip")}
      about={t("A file that is already there gets a new version, so nothing is lost.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={busy || unpack.isPending}
            why={label ? null : t("Choose a zip first")}
            onClick={() => void go()}
          >
            {t("Unpack")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {!zip && (
          <>
            <input
              ref={input}
              type="file"
              accept=".zip,application/zip"
              hidden
              onChange={(e) => setPicked(e.target.files?.[0] ?? null)}
            />
            <div className="flex items-center gap-3">
              <Button onClick={() => input.current?.click()}>{t("Choose a zip")}</Button>
              <span className="min-w-0 truncate text-fg2">{picked?.name}</span>
            </div>
          </>
        )}
        <Field label={t("Unpack into this folder")} error={unpack.error?.message}>
          <Input value={target} onChange={(e) => setInto(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}
