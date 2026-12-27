import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, ErrorNote, bytes } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { TOPICS } from "./common";
import { useQueryClient } from "@tanstack/react-query";

/** Taking the background away needs a small model on this computer; say what it is before fetching it. */
export function Matte({ checked, onChange }: { checked?: boolean; onChange?: (on: boolean) => void } = {}) {
  const can = useCan();
  const owner = useOwner();
  const query = useQueryClient();
  const tools = useOp("content.tools", {}, { topics: TOPICS, enabled: can("content.tools") });
  const install = useAction("content.tool_install", {
    quiet: true,
    onSuccess: () => {
      for (const op of [
        "market.search",
        "market.installed",
        "market.get",
        "content.tools",
        "content.capabilities",
      ])
        void query.invalidateQueries({ queryKey: [op] });
    },
  });
  const m = tools.data?.find((x) => x.name === "model:u2netp");
  if (checked && onChange) return <Checkbox label={t("Remove background")} checked onChange={onChange} />;
  if (!tools.isEnabled) return null;
  if (tools.error) return <ErrorNote error={tools.error} onRetry={() => void tools.refetch()} />;
  if (!m)
    return (
      <p className="text-sm text-fg2">
        {tools.isPending ? t("Checking background removal") : t("Background removal unavailable")}
      </p>
    );
  if (m.installed && onChange)
    return <Checkbox label={t("Remove background")} checked={false} onChange={onChange} />;
  if (m.installed)
    return <p className="text-sm text-fg2">{t("The background is taken away on this computer.")}</p>;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-line p-3 text-sm">
      <p>{t("This needs {title}, which is not on this computer yet.", { title: m.title })}</p>
      <p className="text-fg2">{said(m.enables)}</p>
      <p className="text-fg2 wrap-anywhere">
        {[m.size_bytes ? bytes(m.size_bytes) : null, t("Licence: {licence}", { licence: m.licence }), m.url]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {owner && can("content.tool_install") && m.installable && (
        <div>
          <Button
            size="sm"
            busy={install.isPending}
            onClick={() => install.mutate({ name: m.name, agree: true })}
          >
            {t("Fetch it")}
          </Button>
        </div>
      )}
      {install.error && <ErrorNote error={install.error} />}
    </div>
  );
}
