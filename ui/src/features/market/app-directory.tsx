import { sameAddress } from "@/features/connections/plugin-folder";
import { ChevronRight, Globe2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { McpServer } from "@/contracts";
import { useAction, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { AppMark } from "@/features/connections/app-mark";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, SearchField, Segmented, Select, Waiting } from "@/kit";
import { closePanel, openPanel } from "@/shell/panel";
import { Link, useQueryValue } from "@/shell/router";
import {
  guides,
  localAccounts,
  matchesApp,
  publicGuides,
  searchAllowed,
  webAccounts,
  type AppGuide,
} from "./app-catalog";
import { AppConnectorReview } from "./app-connector-review";
import { AppProgramReview } from "./app-program-review";
import { AppReview, type ReviewTarget } from "./app-review";
import { AppServiceReview } from "./app-service-review";
import {
  directService,
  matchesProgram,
  serviceMcp,
  serviceMcpGuides,
  serviceProgram,
  serviceWeb,
} from "./app-service-routes";
import {
  categories,
  categoryNames,
  searchServices,
  serviceById,
  serviceByName,
  serviceLink,
  type Category,
  type Service,
} from "./app-services-index";

type Filter = "all" | "direct" | "local" | "check" | "login" | "key" | "unsupported" | "added";

export function AppDirectory() {
  const ws = useWorkspace();
  const server = useCurrentServer();
  return <Directory key={JSON.stringify([server.id, ws.id])} />;
}

function Directory() {
  const ws = useWorkspace().id;
  const saved = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const [term, search] = useState("");
  const query = term.trim().toLowerCase();
  const [filter, setFilter] = useState<Filter>("all");
  const [category, setCategory] = useState<Category | "all">("all");
  const [app, select] = useQueryValue("app");
  const [panel] = useQueryValue("panel");
  const [target, review] = useState<ReviewTarget>();
  const canSearch = useHas("mcp.directory");
  const local = guides();
  const aliases = serviceMcpGuides(local);
  const allGuides = [...local, ...aliases];
  const byName = new Map(allGuides.map((g) => [g.name, g]));
  const listing = app ? serviceById.get(app) : undefined;
  const direct = listing && directService(listing);
  const program = listing && serviceProgram(listing);
  const preset = listing && serviceMcp(listing);
  const preview = listing ? byName.get(listing.name) : local.find((g) => g.id === app);
  // Bookmarks can only open something included in the UI. Account and server
  // selection always come from this workspace, never from the address bar.
  const selected =
    listing && preset
      ? { guide: preview, url: preset.dest.url, preset: preset.dest }
      : preview
        ? { guide: preview, url: preview.url }
        : app
          ? undefined
          : target;
  const hasPreset = !!(preset || preview?.web || program);
  const managing = !!(direct || hasPreset) && !!panel && /^(connector|mcp):/.test(panel);
  const wasManaging = useRef(managing);
  const { refetch } = saved;
  useEffect(() => {
    if (wasManaging.current && !managing && hasPreset) void refetch();
    wasManaging.current = managing;
  }, [managing, hasPreset, refetch]);
  const close = () => {
    review(undefined);
    if (app) select(null);
  };
  const refresh = () => void refetch();
  const rows = saved.error ? undefined : saved.data;
  const accounts = useMemo(() => webAccounts(rows ?? [], ws), [rows, ws]);
  const locals = useMemo(() => localAccounts(rows ?? [], ws), [rows, ws]);
  const matches = local.filter((g) => {
    if (aliases.some((alias) => alias.url === g.url)) return false;
    const service = serviceByName.get(g.name);
    if (category !== "all" && service?.category !== category) return false;
    if (!matchesApp(g, query)) return false;
    if (filter === "check") return !g.login && !service;
    if (filter === "login") return g.login && !service;
    return filter === "all" && !service;
  });
  const listings =
    filter === "added"
      ? []
      : searchServices(query, category, byName).filter((s) => {
          if (filter === "direct") return !!directService(s);
          if (filter === "local") return !!serviceProgram(s);
          const guide = byName.get(s.name);
          if (filter === "unsupported") return !directService(s) && !serviceProgram(s) && !guide;
          if (filter === "key") return !!guide?.web?.fields.length;
          if (filter === "login") return !!guide?.login;
          if (filter === "check") return guide?.login === false && !guide.web?.fields.length;
          return true;
        });
  const added =
    filter === "added"
      ? accounts.filter((s) => {
          const haystack = [s.title, s.transport.url, ...s.tools.map((tool) => tool.name)]
            .join(" ")
            .toLowerCase();
          return (
            query.split(/\s+/).every((word) => haystack.includes(word)) ||
            allGuides.some((g) => sameAddress(g.url, s.transport.url) && matchesApp(g, query))
          );
        })
      : [];
  const addedLocals =
    filter === "added"
      ? locals.filter((s) => {
          const haystack = [
            s.title,
            s.transport.command,
            ...(s.transport.args ?? []),
            ...s.tools.map((tool) => tool.name),
          ]
            .join(" ")
            .toLowerCase();
          return query.split(/\s+/).every((word) => haystack.includes(word));
        })
      : [];
  const guideDetails = (g: AppGuide) => (
    <Details
      name={g.name}
      url={g.url}
      category={serviceByName.get(g.name)?.category}
      note={
        accounts.some((s) => sameAddress(s.transport.url, g.url))
          ? t("Already added")
          : g.login
            ? t("Browser sign-in")
            : t("Check first")
      }
    />
  );
  return (
    <section aria-label={t("App directory")}>
      <h2 className="text-lg font-semibold">{t("Find an app for a task")}</h2>
      <p className="mt-1 text-sm text-fg2">
        {t("Browse services by name or category. Open a service to see its setup and account options.")}
      </p>
      {managing && listing && (
        <Button size="sm" onClick={closePanel}>
          {t("Back to {name} review", { name: listing.name })}
        </Button>
      )}
      <div className="my-4 flex flex-wrap items-center gap-3">
        <SearchField
          className="min-w-0 flex-1 basis-56"
          value={term}
          maxLength={120}
          onChange={search}
          autoComplete="off"
          placeholder={t("Search apps, tasks or websites")}
        />
        <Select<Category | "all">
          label={t("App category")}
          value={filter === "added" ? "all" : category}
          onChange={setCategory}
          disabled={filter === "added"}
          options={[
            { value: "all", label: t("All categories") },
            ...categories.map((c) => ({ value: c, label: t(categoryNames[c]) })),
          ]}
        />
        <Segmented<Filter>
          label={t("Setup")}
          value={filter}
          onChange={setFilter}
          options={[
            { value: "all", label: t("All") },
            { value: "direct", label: t("Direct setup") },
            { value: "local", label: t("Local program") },
            { value: "check", label: t("Check first") },
            { value: "login", label: t("Browser sign-in") },
            { value: "key", label: t("Access key") },
            { value: "unsupported", label: t("No built-in setup") },
            { value: "added", label: t("Added") },
          ]}
        />
      </div>
      {app && !preview && !listing && (
        <div role="alert" className="flex flex-wrap items-center gap-2">
          {t("This app is not in the included directory.")}
          <Button size="sm" onClick={close}>
            {t("Dismiss")}
          </Button>
        </div>
      )}
      {filter === "added" ? (
        saved.error ? (
          <ErrorNote error={saved.error} onRetry={refresh} />
        ) : !rows ? (
          <Waiting />
        ) : added.length || addedLocals.length ? (
          <div className="grid gap-x-6 md:grid-cols-2">
            {added.map((s) => {
              const url = s.transport.url;
              const guide = allGuides.find((g) => sameAddress(g.url, url));
              return (
                <button
                  key={s.id}
                  type="button"
                  className={row}
                  onClick={() => review({ url, guide, account: s.id })}
                >
                  <Details name={cleanText(s.title)} url={url} note={accountState(s)} />
                </button>
              );
            })}
            {addedLocals.map((s) => (
              <button key={s.id} type="button" className={row} onClick={() => openPanel("mcp", s.id)}>
                <Details
                  name={cleanText(s.title)}
                  url={[s.transport.command, ...(s.transport.args ?? [])].join(" ")}
                  note={accountState(s)}
                />
              </button>
            ))}
          </div>
        ) : (
          <p role="status">
            {accounts.length || locals.length
              ? t("No matches. Try another name or filter.")
              : t("No apps added yet.")}
          </p>
        )
      ) : (
        <>
          {listings.length > 0 && (
            <ServiceResults key={JSON.stringify([query, category, filter])} listings={listings}>
              {(s) => {
                const guide = byName.get(s.name);
                const localProgram = serviceProgram(s);
                return guide && !guide.web && !serviceMcp(s) ? (
                  <Link className={row} to={"/market?view=apps&app=" + guide.id}>
                    {guideDetails(guide)}
                  </Link>
                ) : (
                  <ServiceLink
                    service={s}
                    added={
                      (!!guide &&
                        accounts.some((account) => sameAddress(account.transport.url, guide.url))) ||
                      (!!localProgram && locals.some((account) => matchesProgram(localProgram, account)))
                    }
                  />
                );
              }}
            </ServiceResults>
          )}
          {!matches.length && !listings.length && (
            <p role="status">{t("No included apps match. Try another name or filter.")}</p>
          )}
          {[...new Set(matches.map((g) => g.task))].map((task) => (
            <section key={task} aria-label={task} className="mb-5">
              <h3 className="mb-1 font-medium">{task}</h3>
              <div className="grid gap-x-6 md:grid-cols-2">
                {matches
                  .filter((g) => g.task === task)
                  .map((g) => (
                    <Link key={g.id} className={row} to={"/market?view=apps&app=" + g.id}>
                      {guideDetails(g)}
                    </Link>
                  ))}
              </div>
            </section>
          ))}
          {canSearch && filter === "all" && category === "all" && !!query && (
            <PublicSearch key={term.trim()} term={term.trim()} local={allGuides} review={review} />
          )}
        </>
      )}
      {listing && direct ? (
        <AppConnectorReview
          key={listing.id}
          service={listing}
          route={direct}
          open={!managing}
          close={close}
        />
      ) : listing && program ? (
        <AppProgramReview
          key={listing.id}
          service={listing}
          program={program}
          accounts={locals}
          refreshing={saved.isFetching || !saved.data}
          unavailable={!!saved.error}
          refresh={refresh}
          close={close}
          open={!managing}
          onManage={(id) => openPanel("mcp", id)}
        />
      ) : selected ? (
        rows || hasPreset ? (
          <AppReview
            key={JSON.stringify([app, selected.url, selected.account])}
            target={selected}
            accounts={accounts}
            refreshing={saved.isFetching || (hasPreset && !saved.data)}
            unavailable={!!saved.error}
            refresh={refresh}
            close={close}
            open={!managing}
            onManage={hasPreset ? (id) => openPanel("mcp", id) : undefined}
          />
        ) : saved.error ? (
          <ErrorNote error={saved.error} onRetry={refresh} />
        ) : (
          <Waiting />
        )
      ) : (
        listing && (
          <AppServiceReview
            key={listing.id}
            service={listing}
            accounts={accounts}
            loading={saved.isFetching}
            unavailable={!!saved.error}
            refresh={refresh}
            close={close}
          />
        )
      )}
    </section>
  );
}

const pageSize = 18;
function ServiceResults({
  listings,
  children,
}: {
  listings: Service[];
  children: (s: Service) => ReactNode;
}) {
  const [page, setPage] = useState(0);
  const heading = useRef<HTMLHeadingElement>(null);
  const start = page * pageSize;
  const end = Math.min(start + pageSize, listings.length);
  function turn(next: number) {
    setPage(next);
    heading.current?.focus();
  }
  return (
    <section className="mb-5" aria-label={t("Included services")}>
      <h3
        tabIndex={-1}
        ref={heading}
        className="mb-2 text-sm font-medium"
        aria-live="polite"
        aria-atomic="true"
      >
        {t("Services {first}–{last} of {total}", { first: start + 1, last: end, total: listings.length })}
      </h3>
      <ul className="grid gap-x-6 md:grid-cols-2">
        {listings.slice(start, end).map((s) => (
          <li key={s.id}>{children(s)}</li>
        ))}
      </ul>
      {listings.length > pageSize && (
        <div className="mt-2 flex flex-wrap gap-2">
          <Button size="sm" onClick={() => turn(page - 1)} disabled={page === 0}>
            {t("Previous page")}
          </Button>
          <Button size="sm" onClick={() => turn(page + 1)} disabled={end === listings.length}>
            {t("Next page")}
          </Button>
        </div>
      )}
    </section>
  );
}

function setupLabel(service: Service) {
  if (directService(service)) return t("Direct setup");
  if (serviceProgram(service)) return t("Local program");
  if (serviceMcp(service)) return t("Review setup");
  const plan = serviceWeb(service);
  if (!plan) return t("No built-in setup");
  if (plan.login && plan.fields.length) return t("Sign in or use a key");
  if (plan.fields.length) return t("Access key");
  return plan.login ? t("Browser sign-in") : t("Check first");
}

export function ServiceLink({ service, added }: { service: Service; added?: boolean }) {
  return (
    <Link className={row} to={serviceLink(service)}>
      <span className="min-w-0 flex-1">
        <bdi className="font-medium wrap-anywhere">{service.name}</bdi>
        <span className="block text-xs text-fg2">{t(categoryNames[service.category])}</span>
      </span>
      <span className="text-xs text-fg2">{added ? t("Already added") : setupLabel(service)}</span>
      <ChevronRight aria-hidden className="shrink-0 text-mute" size={16} />
    </Link>
  );
}

const row = "flex min-w-0 items-center gap-3 rounded-lg border-t border-line p-2.5 text-left hover:bg-hover";
function Details({
  name,
  url,
  note,
  category,
}: {
  name: string;
  url: string;
  note: string;
  category?: Category;
}) {
  return (
    <>
      <AppMark id={name.toLowerCase()} />
      <span className="min-w-0 flex-1">
        <span className="flex flex-wrap items-center gap-x-2">
          <bdi className="font-medium wrap-anywhere">{name}</bdi>
          {category && <span className="text-xs text-fg2">{t(categoryNames[category])}</span>}
          <span className="text-xs text-fg2">{note}</span>
        </span>
        <span className="block break-all text-sm text-mute" dir="ltr">
          {url}
        </span>
      </span>
      <ChevronRight aria-hidden className="shrink-0 text-mute" size={16} />
    </>
  );
}

function accountState(s: McpServer) {
  if (!s.enabled) return t("Switched off");
  if (s.asking || s.state === "failed") return t("Needs you");
  if (s.state !== "ready") return t("Not tried yet");
  return tn(s.tools.length, "1 tool listed", "{n} tools listed");
}

function PublicSearch({
  term,
  local,
  review,
}: {
  term: string;
  local: AppGuide[];
  review: (target: ReviewTarget) => void;
}) {
  const lookup = useAction("mcp.directory", { quiet: true });
  if (!searchAllowed(term)) return null;
  const entries = publicGuides(lookup.data?.entries ?? [], local);
  const more = lookup.data?.cursor;
  return (
    <section className="mb-5 space-y-2 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          icon={Globe2}
          busy={lookup.isPending}
          onClick={() => lookup.mutate({ query: term })}
        >
          {t("Search public MCP directory")}
        </Button>
        <p className="text-fg2">
          {t(
            "Only a public search sends the app name to registry.modelcontextprotocol.io. Check the address before sharing access.",
          )}
        </p>
      </div>
      {lookup.error && <ErrorNote error={lookup.error} />}
      {lookup.data && (
        <>
          <p className="font-medium">
            {t("Public results are unreviewed. Confirm the service address before connecting.")}
          </p>
          {entries.length ? (
            <div className="grid gap-x-6 md:grid-cols-2">
              {entries.map((entry) => (
                <button
                  className={row}
                  key={entry.url}
                  type="button"
                  onClick={() => review({ url: entry.url })}
                >
                  <Details name={entry.name} url={entry.url} note={t("Public listing")} />
                </button>
              ))}
            </div>
          ) : (
            <p>{t("No additional supported web addresses on this page.")}</p>
          )}
          {more && (
            <Button size="sm" onClick={() => lookup.mutate({ query: term, cursor: more })}>
              {t("Next results")}
            </Button>
          )}
        </>
      )}
    </section>
  );
}
