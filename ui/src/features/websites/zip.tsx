/** The zip of a handover, saved where the browser saves downloads. */
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import type { Zip } from "./types";

export function DownloadZip({
  siteId,
  handoverId,
  kind = "plain",
}: {
  siteId: string;
  handoverId: string;
  kind?: "primary" | "plain";
}) {
  const get = useAction("sites.download", {
    quiet: true,
    onSuccess: (out) => {
      const z = out as Zip;
      const raw = Uint8Array.from(atob(z.base64), (c) => c.charCodeAt(0));
      const url = URL.createObjectURL(new Blob([raw], { type: "application/zip" }));
      Object.assign(document.createElement("a"), { href: url, download: z.name }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  return (
    <Button
      kind={kind}
      busy={get.isPending}
      onClick={() => get.mutate({ site_id: siteId, handover_id: handoverId })}
    >
      {t("Download the zip")}
    </Button>
  );
}
