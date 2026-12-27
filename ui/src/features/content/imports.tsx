import { ImagePlus, Plus } from "lucide-react";
import { useRef, useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, toast } from "@/kit";
import { useMay } from "@/shell/role";

/** Keep a project open while adding its source pictures to the library. */
export function AddFiles({
  photos = false,
  onAdded,
  quiet,
}: {
  photos?: boolean;
  quiet?: boolean;
  onAdded?: () => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [reading, setReading] = useState(false);
  const may = useMay("content.asset_import");
  const add = useAction("content.asset_import", { quiet: true });
  if (!may) return null;
  async function pick(files: FileList | null) {
    if (reading || !files?.length) return;
    const selected = Array.from(files);
    if (input.current) input.current.value = "";
    setReading(true);
    let done = 0,
      duplicates = 0;
    try {
      for (const f of selected) {
        try {
          const base64 = await asBase64(f);
          const result = await add.mutateAsync({ base64, name: f.name, tags: [] });
          if (result.duplicate) duplicates++;
          else done++;
        } catch (e) {
          toast({
            title: e instanceof Error ? e.message : t("Could not read {name}", { name: f.name }),
            tone: "trouble",
          });
        }
      }
      if (done) toast(done === 1 ? t("File added") : t("{n} files added", { n: done }));
      if (duplicates) toast(t("Already in the library · {n}", { n: duplicates }));
      if (done || duplicates) onAdded?.();
    } finally {
      setReading(false);
    }
  }
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        accept={photos ? "image/*" : "image/*,video/*,audio/*,.ttf,.otf"}
        onChange={(e) => void pick(e.target.files)}
      />
      <Button
        kind={photos || quiet ? "plain" : "primary"}
        size={photos ? "sm" : undefined}
        icon={photos ? ImagePlus : Plus}
        busy={reading}
        onClick={() => input.current?.click()}
      >
        {photos ? t("Add photos") : t("Add files")}
      </Button>
    </>
  );
}

function asBase64(f: File): Promise<string> {
  return new Promise((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result).split(",")[1] ?? "");
    r.onerror = () => fail(r.error);
    r.onabort = () => fail(r.error);
    r.readAsDataURL(f);
  });
}
