import { AppPackages } from "./app-packages";
import { sameAddress } from "@/features/connections/plugin-folder";
import { ChevronRight, Globe2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { SavedApps, type SavedListing } from "./app-saved";
import { taskFor } from "./app-tasks";
import { useAction, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { AppMark } from "@/features/connections/app-mark";
import { t } from "@/i18n";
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
  variantLabel,
  type Category,
  type Service,
} from "./app-services-index";

const filters = ["all", "direct", "local", "check", "login", "key", "unsupported", "added"] as const;
type Filter = (typeof filters)[number];

export function AppDirectory() {
  const ws = useWorkspace();
  const server = useCurrentServer();
  return <Directory key={JSON.stringify([server.id, ws.id])} />;
}

function Directory() {
  const ws = useWorkspace().id;
  const saved = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const [term, search] = useState("");
  const searchInput = useRef<HTMLInputElement>(null);
  const query = term.trim().toLowerCase();
  const [setup, setSetup] = useQueryValue("setup");
  const filter = filters.find((value) => value === setup) ?? "all";
  const setFilter = (next: Filter) => setSetup(next === "all" ? null : next);
  const [category, setCategory] = useState<Category | "all">("all");
  const [app, select] = useQueryValue("app");
  const [panel] = useQueryValue("panel");
  const [savedListing, show] = useState<SavedListing>();
  const [target, review] = useState<ReviewTarget>();
  const canSearch = useHas("mcp.directory");
  const local = guides();
  const aliases = serviceMcpGuides(local);
  const allGuides = [...aliases, ...local];
  const byName = new Map(allGuides.map((g) => [g.name, g]));
  const guideFor = (s: Service) => (serviceByName.has(s.name) ? byName.get(s.name) : undefined);
  const listing = app ? serviceById.get(app) : savedListing?.service;
  const direct = listing && directService(listing);
  const program = listing && serviceProgram(listing);
  const preset = listing && serviceMcp(listing);
  const preview = listing ? guideFor(listing) : local.find((g) => g.id === app);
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
  const managing = !!(listing || selected) && !!panel && /^(connector|mcp|package):/.test(panel);
  const wasManaging = useRef(managing);
  const { refetch } = saved;
  useEffect(() => {
    if (wasManaging.current && !managing) void refetch();
    wasManaging.current = managing;
  }, [managing, refetch]);
  const close = () => {
    review(undefined);
    show(undefined);
    if (app) select(null);
  };
  const refresh = () => void refetch();
  function browse(category: Category | "all") {
    close();
    search("");
    setFilter("all");
    setCategory(category);
    requestAnimationFrame(() => searchInput.current?.focus());
  }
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
      : searchServices(query, category, byName, filter === "unsupported").filter((s) => {
          if (filter === "direct") return !!directService(s);
          if (filter === "local") return !!serviceProgram(s);
          const guide = guideFor(s);
          if (filter === "unsupported") return !directService(s) && !serviceProgram(s) && !guide;
          if (filter === "key") return !!guide?.web?.fields.length;
          if (filter === "login") return !!guide?.login;
          if (filter === "check") return guide?.login === false && !guide.web?.fields.length;
          return true;
        });
  const guideDetails = (g: AppGuide) => (
    <Details
      name={g.name}
      url={g.url}
      category={serviceByName.get(g.name)?.category}
      note={
        accounts.some((s) => sameAddress(s.transport.url, g.url))
          ? t("Saved in this workspace")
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
        {t(
          "Search for a task like appointments or leads. Added shows saved accounts and their last tool lists.",
        )}
      </p>
      {managing && listing && (
        <Button size="sm" onClick={closePanel}>
          {t("Back to {name} review", { name: listing.name })}
        </Button>
      )}
      <div className="my-4 flex flex-wrap items-center gap-3">
        <SearchField
          ref={searchInput}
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
      {(filter === "added" || (filter === "all" && category === "all" && !!query)) && (
        <>
          {saved.error ? <ErrorNote error={saved.error} onRetry={refresh} /> : !rows && <Waiting />}
          <SavedApps
            query={query}
            guides={allGuides}
            web={accounts}
            local={locals}
            review={review}
            show={show}
            only={filter === "added" && !!rows}
            reset={() => browse("all")}
          />
        </>
      )}
      {filter === "all" && category === "all" && <AppPackages query={query} />}
      {filter !== "added" && (
        <>
          {listings.length > 0 && (
            <ServiceResults key={JSON.stringify([query, category, filter])} listings={listings}>
              {(s) => {
                const guide = guideFor(s);
                const localProgram = serviceProgram(s);
                return guide && !guide.web && !serviceMcp(s) ? (
                  <Link className={row} to={serviceLink(guide, filter)}>
                    {guideDetails(guide)}
                  </Link>
                ) : (
                  <ServiceLink
                    service={s}
                    filter={filter}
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
            <div className="flex flex-wrap items-center gap-2">
              <p role="status">{t("No included apps match. Try another name or filter.")}</p>
              <Button size="sm" onClick={() => browse("all")}>
                {t("Clear filters")}
              </Button>
            </div>
          )}
          {[...new Set(matches.map((g) => g.task))].map((task) => (
            <section key={task} aria-label={task} className="mb-5">
              <h3 className="mb-1 font-medium">{task}</h3>
              <div className="grid gap-x-6 md:grid-cols-2">
                {matches
                  .filter((g) => g.task === task)
                  .map((g) => (
                    <Link key={g.id} className={row} to={serviceLink(g, filter)}>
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
          selected={
            !app && savedListing && "connector" in savedListing.account ? savedListing.account : undefined
          }
          open={!managing}
          close={close}
        />
      ) : listing && program ? (
        <AppProgramReview
          key={listing.id}
          service={listing}
          program={program}
          account={!app ? savedListing?.account.id : undefined}
          accounts={locals}
          refreshing={saved.isFetching || !saved.data}
          unavailable={!!saved.error}
          refresh={refresh}
          close={close}
          open={!managing}
          onManage={(id) => openPanel("mcp", id)}
        />
      ) : selected ? (
        rows || preview?.web || preset || selected.account || saved.data ? (
          <AppReview
            key={JSON.stringify([app, selected.url, selected.account])}
            target={selected}
            accounts={accounts}
            refreshing={saved.isFetching || !saved.data}
            unavailable={!!saved.error}
            refresh={refresh}
            close={close}
            open={!managing}
            onManage={(id) => openPanel("mcp", id)}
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
            open={!managing}
            browse={() => browse(listing.category)}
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
  const preset = serviceMcp(service);
  if (preset) return preset.authorize ? t("Browser sign-in") : t("Check first");
  const plan = serviceWeb(service);
  if (!plan) return t("No built-in setup");
  if (plan.login && plan.fields.length) return t("Sign in or use a key");
  if (plan.fields.length) return t("Access key");
  return plan.login ? t("Browser sign-in") : t("Check first");
}

export function ServiceLink({
  service,
  added,
  filter,
}: {
  service: Service;
  added?: boolean;
  filter?: Filter;
}) {
  const task = taskFor(service.name);
  return (
    <Link className={row} to={serviceLink(service, filter)}>
      <span className="min-w-0 flex-1">
        <bdi className="font-medium wrap-anywhere">{service.name}</bdi>
        <span className="block text-xs text-fg2">
          {variantLabel(service.name) ?? (task ? t(task.label) : t(categoryNames[service.category]))}
        </span>
      </span>
      <span className="max-w-[45%] text-right text-xs text-fg2">
        {setupLabel(service)}
        {added && <span className="block">{t("Saved in this workspace")}</span>}
      </span>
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
