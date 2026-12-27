import { useQueryClient } from "@tanstack/react-query";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, bytes, confirm, toast } from "@/kit";
import { useMay } from "@/shell/role";
import type { Detail } from "./words";

/** Local models have their own installer. Show exactly what agreement covers. */
export function ToolDownload({ d }: { d: Detail }) {
  const can = useMay("content.tool_install");
  const cache = useQueryClient();
  const download = useAction("content.tool_install", {
    quiet: true,
    onSuccess: () => {
      // Unlike market.install, downloading a model emits no package event.
      for (const op of [
        "market.search",
        "market.installed",
        "market.get",
        "content.tools",
        "content.capabilities",
      ])
        void cache.invalidateQueries({ queryKey: [op] });
      toast(t("Installed on this computer"));
    },
  });
  const tool = d.about as { name?: string; size_bytes?: number; url?: string; installable?: boolean } | null;
  if (
    !can ||
    d.identity.kind !== "built_in" ||
    !tool?.installable ||
    !tool.name ||
    !tool.size_bytes ||
    !tool.url
  )
    return null;
  const name = tool.name;
  const size = bytes(tool.size_bytes);
  return (
    <div className="min-w-0 space-y-2">
      <p className="break-all text-sm text-fg2">
        {size} · {d.licence} · {tool.url}
      </p>
      <Button
        kind="primary"
        busy={download.isPending}
        disabled={download.isSuccess}
        onClick={async () => {
          if (
            await confirm({
              title: t("Download {title}?", { title: d.title }),
              about: [size, d.licence, tool.url].join(" · "),
              action: t("Download"),
            })
          )
            download.mutate({ name, agree: true });
        }}
      >
        {t("Download")}
      </Button>
      {download.error && <ErrorNote error={download.error} />}
    </div>
  );
}
