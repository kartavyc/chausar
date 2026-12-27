import { ImportPlugin } from "@/features/connections/import-plugin";
import { Blocks, ChevronRight } from "lucide-react";
import { useState } from "react";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { AppOption, Directory } from "@/features/connections/directory";
import { Add } from "@/features/connections/servers";
import { matchingServers, type Destination } from "@/features/connections/catalog";
import type { Listing } from "./words";

// Directory shortcuts and installed packages are different objects. Only
// collapse an exact built-in package whose destination we ship ourselves.
const builtInServers: Record<string, string> = {
  "https://mcp.notion.com/mcp": "notion",
  // Stripe and GitHub ship with manual tokens. Keep their browser paths.
};
export function useAppChoices(query: string, packages: Listing[], allowed: boolean) {
  const owner = useOwner();
  const can = useHasAll(["mcp.list", "mcp.add", "mcp.test", "mcp.sign_in"]);
  const show = allowed && owner === true && can;
  const list =
    query.trim() && show
      ? matchingServers(query).filter(
          (d) =>
            !packages.some(
              (p) => p.kind === "mcp" && p.identity.kind === "built_in" && p.id === builtInServers[d.url],
            ),
        )
      : [];
  return { show, list };
}

export function AppChoices({ list, query }: { list: Destination[]; query: string }) {
  const ws = useWorkspace();
  return <Choices key={ws.id} list={list} query={query} />;
}
function Choices({ list, query }: { list: Destination[]; query: string }) {
  const [directory, open] = useState(false);
  const [add, setAdd] = useState<Destination>();
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"], enabled: directory || list.length > 0 });
  function choose(dest: Destination) {
    open(false);
    setAdd(dest);
  }
  const title = list.length ? t("Apps for chat") : t("App directory");
  return (
    <section aria-label={title} className={query ? "mb-5" : undefined}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {query && <h2 className="flex-1 text-base font-semibold">{title}</h2>}
        <Button size="sm" icon={Blocks} onClick={() => open(true)}>
          {t("Browse apps")}
          <ChevronRight size={14} aria-hidden />
        </Button>
        <ImportPlugin />
      </div>
      {list.length > 0 && (
        <>
          <p className="mt-1 text-sm text-fg2">
            {t("Connect tools for your agents here. Packages and direct connections are listed separately.")}
          </p>
          {servers.error ? (
            <ErrorNote error={servers.error} onRetry={() => void servers.refetch()} />
          ) : servers.data ? (
            <div className="mt-3 grid gap-3 md:grid-cols-2">
              {list.slice(0, 6).map((d) => (
                <AppOption
                  card
                  key={d.url}
                  destination={d}
                  servers={servers.data ?? []}
                  onChoose={choose}
                  onClose={() => open(false)}
                />
              ))}
            </div>
          ) : (
            <Waiting />
          )}
          {list.length > 6 && (
            <Button size="sm" kind="ghost" onClick={() => open(true)}>
              {t("See all {n} matching apps", { n: list.length })}
            </Button>
          )}
        </>
      )}
      {directory && (
        <Directory
          servers={servers.data ?? []}
          initial={query}
          onChoose={choose}
          onClose={() => open(false)}
        />
      )}
      {add && <Add initial={add} onClose={() => setAdd(undefined)} />}
    </section>
  );
}
