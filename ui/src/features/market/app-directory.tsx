import { sameAddress } from "@/features/connections/plugin-folder";
import { ChevronRight, Globe2 } from "lucide-react";
import { useState } from "react";
import type { McpServer } from "@/contracts";
import { useAction, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { AppMark } from "@/features/connections/app-mark";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Load, SearchField, Segmented } from "@/kit";
import { Link, useQueryValue } from "@/shell/router";
import { guides, matchesApp, publicGuides, searchAllowed, webAccounts, type AppGuide } from "./app-catalog";
import { AppReview, type ReviewTarget } from "./app-review";

type Filter = "all" | "check" | "login" | "added";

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
  const [app, select] = useQueryValue("app");
  const [target, review] = useState<ReviewTarget>();
  const canSearch = useHas("mcp.directory");
  const local = guides();
  const preview = local.find((d) => d.id === app);
  // Only an included guide has a bookmark. A link cannot name a server,
  // preselect a saved account, start a check or populate a draft.
  const selected: ReviewTarget | undefined = preview ? { guide: preview, url: preview.url } : target;
  const matches = local.filter(
    (item) =>
      matchesApp(item, query) &&
      (filter === "all" || (filter === "login" && item.login) || (filter === "check" && !item.login)),
  );
  return (
    <section aria-label={t("Apps for chat")}>
      <h2 className="text-lg font-semibold">{t("Find an app for a task")}</h2>
      <p className="mt-1 text-sm text-fg2">
        {t("Browse locally. Review the address, then check which tools the service offers for chat.")}
      </p>
      <div className="my-4 flex flex-wrap items-center gap-3">
        <SearchField
          className="min-w-0 flex-1 basis-64"
          value={term}
          maxLength={120}
          onChange={search}
          autoComplete="off"
          placeholder={t("Search apps, tasks or websites")}
        />
        <Segmented<Filter>
          label={t("Setup")}
          value={filter}
          onChange={setFilter}
          options={[
            { value: "all", label: t("All") },
            { value: "check", label: t("Check first") },
            { value: "login", label: t("Browser sign-in") },
            { value: "added", label: t("Added") },
          ]}
        />
      </div>
      {app && !preview && (
        <div role="alert" className="flex flex-wrap items-center gap-2">
          {t("This app is not in the included directory.")}
          <Button size="sm" onClick={() => select(null)}>
            {t("Dismiss")}
          </Button>
        </div>
      )}
      {saved.error ? (
        <ErrorNote error={saved.error} onRetry={() => void saved.refetch()} />
      ) : (
        <Load query={saved}>
          {(rows) => {
            const accounts = webAccounts(rows, ws);
            const added =
              filter !== "added"
                ? []
                : accounts.filter(
                    (s) =>
                      query
                        .split(/\s+/)
                        .every((word) =>
                          [s.title, s.transport.url, ...s.tools.map((tool) => tool.name)]
                            .join(" ")
                            .toLowerCase()
                            .includes(word),
                        ) || local.some((g) => sameAddress(g.url, s.transport.url) && matchesApp(g, query)),
                  );
            return (
              <>
                {filter === "added" ? (
                  added.length ? (
                    <div className="grid gap-x-6 md:grid-cols-2">
                      {added.map((s) => {
                        const url = s.transport.url;
                        const guide = local.find((g) => sameAddress(g.url, url));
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
                    </div>
                  ) : (
                    <p role="status">
                      {accounts.length
                        ? t("No matches. Try another name or filter.")
                        : t("No web apps added yet.")}
                    </p>
                  )
                ) : (
                  <>
                    {canSearch && filter === "all" && !!query && (
                      <PublicSearch key={term.trim()} term={term.trim()} local={local} review={review} />
                    )}
                    {!matches.length && (
                      <p role="status">{t("No included apps match. Try another name or filter.")}</p>
                    )}
                    {[...new Set(matches.map((g) => g.task))].map((task) => (
                      <section key={task} aria-label={task} className="mb-5">
                        <h3 className="mb-1 font-medium">{task}</h3>
                        <div className="grid gap-x-6 md:grid-cols-2">
                          {matches
                            .filter((g) => g.task === task)
                            .map((g) => {
                              const existing = accounts.some((s) => sameAddress(s.transport.url, g.url));
                              return (
                                <Link key={g.id} className={row} to={"/market?view=apps&app=" + g.id}>
                                  <Details
                                    name={g.name}
                                    url={g.url}
                                    note={
                                      existing
                                        ? t("Already added")
                                        : g.login
                                          ? t("Browser sign-in")
                                          : t("Check first")
                                    }
                                  />
                                </Link>
                              );
                            })}
                        </div>
                      </section>
                    ))}
                  </>
                )}
                {selected && (
                  <AppReview
                    key={JSON.stringify([app, selected.url, target?.account])}
                    target={selected}
                    accounts={accounts}
                    refreshing={saved.isFetching}
                    refresh={() => void saved.refetch()}
                    close={() => {
                      review(undefined);
                      if (app) select(null);
                    }}
                  />
                )}
              </>
            );
          }}
        </Load>
      )}
    </section>
  );
}

const row = "flex min-w-0 items-center gap-3 rounded-lg border-t border-line p-2.5 text-left hover:bg-hover";
function Details({ name, url, note }: { name: string; url: string; note: string }) {
  return (
    <>
      <AppMark id={name.toLowerCase()} />
      <span className="min-w-0 flex-1">
        <span className="flex flex-wrap items-center gap-x-2">
          <bdi className="font-medium wrap-anywhere">{name}</bdi>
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
