import { useCallback, useState } from "react";
import { t } from "@/i18n";
import { bytes, useStore } from "@/kit";
import type { FileTransfer } from "./drafts";
import { FileGlyph } from "./parts";

export function thumbnail(file: File) {
  return file.size <= 8 * 1024 * 1024 && /^image\/(png|jpeg|webp)$/i.test(file.type) ? file : undefined;
}

export function Thumb({ file, mime }: { file?: File; mime: string }) {
  const [failed, setFailed] = useState<File>();
  const show = useCallback(
    (node: HTMLImageElement | null) => {
      if (!node || !file) return;
      const url = URL.createObjectURL(file);
      node.src = url;
      return () => URL.revokeObjectURL(url);
    },
    [file],
  );
  if (!file || file === failed) return <FileGlyph mime={mime} />;
  return (
    <img alt="" ref={show} onError={() => setFailed(file)} className="size-8 shrink-0 rounded object-cover" />
  );
}

export function UploadStatus({ transfer }: { transfer: Pick<FileTransfer, "source" | "progress"> }) {
  const { loaded } = useStore(transfer.progress);
  const { size, name } = transfer.source;
  if (loaded === null) return <>{bytes(size)}</>;
  const done = loaded >= size;
  return (
    <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs tabular-nums text-fg2">
      <progress
        aria-label={t("Uploading {name}", { name })}
        max={size || 1}
        value={done ? undefined : loaded}
        className="h-1.5 w-12 max-w-full accent-current"
      />
      <span className="min-w-0 wrap-anywhere">
        {done
          ? t("Finishing upload")
          : `${Math.floor((loaded * 100) / size)}% · ${bytes(loaded)} / ${bytes(size)}`}
      </span>
    </span>
  );
}
