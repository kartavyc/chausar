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
import { Link } from "@/shell/router";
import { guides, matchesApp, type AppGuide } from "./app-catalog";
import { ServiceLink } from "./app-directory";
import { serviceMcpGuides } from "./app-service-routes";
import { ImportRepository } from "./import-repository";
import { searchServices, type Service } from "./app-services-index";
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
  const list: Choice[] = [];
  let services: Service[] = [];
  if (query.trim() && show) {
    const local = guides();
    const aliases = serviceMcpGuides(local);
    const matched = searchServices(query, "all", new Map(aliases.map((g) => [g.name, g])));
    const matchedPresets = new Set(
      aliases.filter((g) => matched.some((s) => s.id === g.id)).map((g) => g.url),
    );
    const covered = (url: string) =>
      packages.some(
        (p) => p.kind === "mcp" && p.identity.kind === "built_in" && p.id === builtInServers[url],
      );
    for (const d of matchingServers(query)) {
      if (!covered(d.url) && !matchedPresets.has(d.url))
        list.push({ ...d, guide: local.find((g) => g.url === d.url), quick: true });
    }
    for (const guide of local) {
      if (
        !covered(guide.url) &&
        !matchedPresets.has(guide.url) &&
        (matchesApp(guide, query) || matched.some((s) => s.name === guide.name)) &&
        !list.some((item) => item.url === guide.url)
      ) {
        list.push({ name: guide.name, url: guide.url, guide });
      }
    }
    const shown = new Set(list.map((item) => item.name));
    for (const guide of local) {
      if (covered(guide.url)) shown.add(guide.name);
    }
    services = matched.filter((item) => !shown.has(item.name));
  }
  return { show, list, services };
}

type Choice = Destination & { guide?: AppGuide; quick?: boolean };

type ChoicesProps = { list: Choice[]; query: string; services?: Service[] };
export function AppChoices(props: ChoicesProps) {
  const ws = useWorkspace();
  return <Choices key={ws.id} {...props} />;
}
function Choices({ list, query, services = [] }: ChoicesProps) {
  const [expanded, expand] = useState<string>();
  const [more, showMore] = useState<string>();
  const [directory, open] = useState(false);
  const [add, setAdd] = useState<Destination>();
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"], enabled: directory || list.length > 0 });
  function choose(dest: Destination) {
    open(false);
    setAdd(dest);
  }
  const title = list.length || services.length ? t("Apps for chat") : t("App directory");
  return (
    <section aria-label={title} className={query ? "mb-5" : undefined}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {query && <h2 className="flex-1 text-base font-semibold">{title}</h2>}
        <Link
          to="/market?view=apps"
          className="inline-flex min-h-8 items-center gap-1 rounded-md px-2 text-sm font-medium text-accent-text hover:bg-hover touch:min-h-10"
        >
          {t("Browse app directory")}
          <ChevronRight size={14} aria-hidden />
        </Link>
        <Button size="sm" icon={Blocks} onClick={() => open(true)}>
          {t("Browse apps")}
          <ChevronRight size={14} aria-hidden />
        </Button>
        <ImportPlugin />
        <ImportRepository />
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
              {list.slice(0, expanded === query ? undefined : 6).map((d) => (
                <div key={d.url} className="min-w-0 space-y-1">
                  {d.quick && (
                    <AppOption
                      card
                      destination={d}
                      servers={servers.data ?? []}
                      onChoose={choose}
                      onClose={() => open(false)}
                    />
                  )}
                  {d.guide && (
                    <Link
                      to={"/market?view=apps&app=" + d.guide.id}
                      className="flex min-w-0 items-center justify-between gap-2 rounded-lg px-2 py-2 text-sm text-accent-text hover:bg-hover"
                    >
                      <span className="min-w-0 wrap-anywhere">
                        <strong>{d.name}</strong> · {d.guide.task}
                        {!d.quick && <span className="block break-all text-fg2">{d.url}</span>}
                      </span>
                      <span className="inline-flex shrink-0 items-center">
                        {t("Review setup")}
                        <ChevronRight size={14} aria-hidden />
                      </span>
                    </Link>
                  )}
                </div>
              ))}
            </div>
          ) : (
            <Waiting />
          )}
          {list.length > 6 && expanded !== query && (
            <Button size="sm" kind="ghost" onClick={() => expand(query)}>
              {t("See all {n} matching apps", { n: list.length })}
            </Button>
          )}
        </>
      )}
      {services.length > 0 && (
        <ul aria-label={t("Included services")} className="mt-3 grid gap-x-6 md:grid-cols-2">
          {services.slice(0, more === query ? undefined : 4).map((service) => (
            <li key={service.id}>
              <ServiceLink service={service} />
            </li>
          ))}
        </ul>
      )}
      {services.length > 4 && more !== query && (
        <Button size="sm" kind="ghost" onClick={() => showMore(query)}>
          {t("See all {n} matching apps", { n: services.length })}
        </Button>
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
