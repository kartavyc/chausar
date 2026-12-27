import { useCall } from "@/engine";
import { t } from "@/i18n";
import { toast, toastError } from "@/kit";
import type { Input } from "@/engine";
import { go } from "@/shell/router";

/** Workflows as files: to keep, to send to someone, to bring in. */
export function useFile() {
  const call = useCall();
  return {
    async save(id: string) {
      try {
        const f = await call("workflows.export", { id });
        const url = URL.createObjectURL(new Blob([JSON.stringify(f, null, 2)], { type: "application/json" }));
        const name = f.title.replace(/[^\p{L}\p{N} _-]+/gu, "").trim() || "workflow";
        Object.assign(document.createElement("a"), { href: url, download: `${name}.json` }).click();
        setTimeout(() => URL.revokeObjectURL(url), 10_000);
      } catch (e) {
        toastError(e as Parameters<typeof toastError>[0]);
      }
    },
    async open(file: File) {
      let read: unknown;
      try {
        read = JSON.parse(await file.text());
      } catch {
        toast({ title: t("This file is not a workflow."), tone: "trouble" });
        return;
      }
      try {
        const w = await call("workflows.import", read as Input<"workflows.import">);
        go(`/workflows/${w.id}`);
      } catch (e) {
        toastError(e as Parameters<typeof toastError>[0]);
      }
    },
  };
}
