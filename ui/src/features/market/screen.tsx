import { AppInstalls } from "./app-packages";
import { CreativeStarts } from "./creative-starts";
import { FileSkills, ImportSkill, useFileSkills } from "./import-skill";
import { ArrowUpRight, BookOpen, SlidersHorizontal } from "lucide-react";
import { useDeferredValue, useEffect } from "react";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Empty,
  ErrorNote,
  List,
  Load,
  Page,
  Row,
  SearchField,
  Section,
  Segmented,
  Status,
  cx,
} from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { go, Link, useQueryValue } from "@/shell/router";
import { AppDirectory } from "./app-directory";
import { AppChoices, useAppChoices } from "./apps";
import { SkillSets, setNames } from "./skill-sets";
import { Gallery } from "./gallery";
import { Sharing } from "./sharing";
import { Sources } from "./sources";
import { ours } from "./catalog-hi";
import { Featured, matches } from "./examples";
import { GoalPicker, goals, included, picks, useReadiness, availability } from "./goals";
import { Rows } from "./rows";
import { type Found, type Kind, type Listing, kindPlural, kinds } from "./words";

export const around = [
  "market",
  "playbooks",
  "agents",
  "skills",
  "workflows",
  "dashboards",
  "connections",
  "mcp_servers",
  "providers",
  "objects",
  "content",
];

type View = "find" | "apps" | "installed" | "sources" | "shared";
const order: Kind[] = ["agent", "workflow", "skill", "dashboard", "connection", "mcp", "creative"];

export default function MarketScreen() {
  const [view] = useQueryValue("view");
  const ws = useWorkspace();
  const [q, setQ] = useQueryValue("q");
  const [kind] = useQueryValue("kind");
  const [app] = useQueryValue("app");
  const owner = useOwner();
  const can = useCan();
  const apps = useHasAll(["mcp.list", "mcp.add", "mcp.test", "mcp.sign_in"]) && owner;
  const shown =
    view === "apps" && apps
      ? "apps"
      : view === "shared"
        ? "shared"
        : view === "sources" && owner
          ? "sources"
          : view === "installed"
            ? "installed"
            : "find";
  const legacy = kind === "playbook" && shown === "find" && !q;
  // Keep previously shared links, including the open package and install dialog.
  useEffect(() => {
    if (!legacy) return;
    const params = new URLSearchParams(window.location.search);
    params.delete("kind");
    params.delete("view");
    go("/playbooks" + (params.size ? "?" + params.toString() : ""), { replace: true });
  }, [legacy]);
  if (legacy) return null;
  return (
    <Page
      title={t("Marketplace")}
      width="wide"
      tools={
        <div className="flex w-full flex-wrap items-center gap-2 py-1">
          <Segmented<View>
            label={t("Show")}
            value={shown}
            onChange={(v) => go(v === "find" ? "/market" : "/market?view=" + v)}
            options={[
              { value: "find", label: t("Discover") },
              ...(apps ? [{ value: "apps" as const, label: t("Apps") }] : []),
              { value: "installed", label: t("Installed") },
              { value: "shared", label: t("Shared") },
              ...(owner && can("market.sources") ? [{ value: "sources" as const, label: t("Sources") }] : []),
            ]}
          />
          {(shown === "find" || shown === "installed") && (
            <SearchField
              aria-label={t("Search the marketplace")}
              className="min-w-0 flex-1 basis-48 narrow:order-last narrow:basis-full"
              placeholder={
                shown === "installed" ? t("Search installed items") : t("Search by task, app or name")
              }
              value={q ?? ""}
              onChange={(v) => setQ(v || null)}
            />
          )}
        </div>
      }
    >
      {owner && (shown === "apps" || shown === "installed") && <AppInstalls key={ws.id} />}
      {shown === "installed" && (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-2 text-sm">
          <span className="text-fg2 wrap-anywhere">{t("Workspace · {name}", { name: ws.name })}</span>
          {apps && (
            <Link className="font-medium text-accent-text hover:underline" to="/market?view=apps&setup=added">
              {t("View saved apps")}
            </Link>
          )}
        </div>
      )}
      {view === "apps" && app && owner !== undefined && !apps && (
        <p role="status">{t("App review is unavailable in this workspace.")}</p>
      )}
      {shown === "apps" ? (
        <AppDirectory />
      ) : shown === "shared" ? (
        <Sharing />
      ) : shown === "sources" ? (
        <Sources />
      ) : (
        <Results
          key={shown}
          installed={shown === "installed"}
          query={q ?? ""}
          kind={kinds.find((k) => k === kind)}
        />
      )}
    </Page>
  );
}

function Results({ installed, query, kind }: { installed: boolean; query: string; kind?: Kind }) {
  // One catalogue per workspace. Filtering here includes translated titles and
  // the example outputs, and avoids rescanning packages on every keystroke.
  const found = useOp(installed ? "market.installed" : "market.search", {}, { topics: around });
  const words = useDeferredValue(query).toLowerCase().trim().split(/\s+/).filter(Boolean);
  if (found.error) return <ErrorNote error={found.error} onRetry={() => void found.refetch()} />;
  return (
    <Load query={found}>
      {(data) => <Browse data={data} words={words} installed={installed} kind={kind} />}
    </Load>
  );
}

function Browse({
  data,
  words,
  installed,
  kind,
}: {
  data: Found;
  words: string[];
  installed: boolean;
  kind?: Kind;
}) {
  const [query] = useQueryValue("q");
  const [filter, filterBy] = useQueryValue("kind");
  const [state, filterState] = useQueryValue("status");
  const isStatus = state === "updates" || state === "setup" || state === "fit";
  const all = data.items.filter((x) => x.kind !== "playbook");
  const sets = words.length ? setNames() : undefined;
  const searched = (x: Listing) => {
    if (!words.length) return true;
    const builtIn = x.identity.kind === "built_in";
    const hay = [
      x.title,
      x.summary,
      x.id,
      x.category,
      x.kind,
      x.publisher.name,
      x.source.title,
      ours(builtIn, x.title),
      ours(builtIn, x.summary),
      kindPlural(x.kind),
      builtIn && x.kind === "skill" ? sets?.get(x.id) : "",
      matches(x),
    ]
      .join(" ")
      .toLowerCase();
    return words.every((w) => hay.includes(w));
  };
  const [goal, choose] = useQueryValue("goal");
  const current = installed || kind === "playbook" ? undefined : goals().find((g) => g.id === goal);
  const browse = !installed && !kind && !words.length && !isStatus;
  const readiness = useReadiness(browse && !!current);
  const result = all.filter((x) => (!current || included(x, current)) && searched(x));
  const entered = kind === "playbook";
  const check = (x: Listing) =>
    state === "setup"
      ? x.installed && x.installed.health.state !== "working"
      : state === "updates"
        ? !!x.update
        : state === "fit"
          ? !!x.fits && !x.installed
          : true;
  const eligible = result.filter(check);
  const includeLocal = !entered && !current && (installed || words.length > 0 || kind === "skill");
  const local = useFileSkills(includeLocal && (!isStatus || state === "setup"), words);
  const localItems = state === "setup" ? local.setup : local.items;
  const localCount = localItems.length;
  const showSkills = !kind || kind === "skill";
  const showLocal = showSkills && localCount > 0;
  const items = eligible.filter((x) => !kind || x.kind === kind);
  const appQuery = words.join(" ");
  const apps = useAppChoices(
    appQuery,
    items,
    !installed && !entered && !current && !isStatus && (!kind || kind === "mcp" || kind === "connection"),
  );
  const updates = items.filter((x) => x.update);
  const setup = items.filter((x) => !x.update && x.installed && x.installed.health.state !== "working");
  const picked = browse ? picks(current, items, readiness) : [];
  const shown = new Set([...updates, ...setup, ...picked]);
  const clear = () => go(installed ? "/market?view=installed" : "/market", { replace: true });
  const filtered = !!(words.length || kind || isStatus || current);
  const bar = (label: string, count: number, selected: boolean, action: () => void) => (
    <button
      key={label}
      type="button"
      aria-pressed={selected}
      onClick={action}
      className={cx(
        "inline-flex min-h-8 items-center gap-1.5 rounded-full px-3 text-sm font-medium touch:min-h-10",
        selected ? "bg-fg text-surface" : "bg-wash text-fg2 hover:bg-press",
      )}
    >
      {label}
      <span className="nums text-xs">{count}</span>
    </button>
  );
  const scope = result.filter((x) => !kind || x.kind === kind);
  const setupCount =
    scope.filter((x) => x.installed && x.installed.health.state !== "working").length +
    (showSkills ? local.setup.length : 0);
  const updateCount = scope.filter((x) => x.update).length;
  const fitCount = scope.filter((x) => x.fits && !x.installed).length;
  const hasApps = apps.list.length > 0 || apps.services.length > 0;
  const showFilters =
    (all.length > 0 || localCount > 0 || filtered) &&
    (!hasApps || !!eligible.length || localCount > 0 || !!kind);
  return (
    <>
      {data.problems.length > 0 && (
        <Section title={t("Sources that could not be read")}>
          <List>
            {data.problems.map((p, i) => (
              <Row key={i} title={said(p)} meta={<Status tone="trouble">{t("Not read")}</Status>} />
            ))}
          </List>
        </Section>
      )}
      {!installed && !entered && (browse || current) && (
        <GoalPicker all={all} current={current} onChoose={(id) => choose(id, true)}>
          {apps.show && <AppChoices list={apps.list} query="" />}
        </GoalPicker>
      )}
      {browse && current?.id === "content" && <CreativeStarts />}
      {picked.length > 0 && (
        <Featured
          items={picked}
          title={current?.label ?? t("Featured")}
          badge={(x) => availability(x, readiness(x))}
        />
      )}
      {showFilters && (
        <div className="mb-6 space-y-2">
          <div role="group" aria-label={t("Kind")} className="flex flex-wrap items-center gap-1.5">
            {bar(hasApps ? t("All packages") : t("All"), eligible.length + localCount, !kind, () =>
              filterBy(null),
            )}
            {order.map((k) =>
              eligible.some((x) => x.kind === k) || filter === k || (k === "skill" && localCount > 0)
                ? bar(
                    kindPlural(k),
                    eligible.filter((x) => x.kind === k).length + (k === "skill" ? localCount : 0),
                    kind === k,
                    () => filterBy(k),
                  )
                : null,
            )}
            {kind === "skill" && !isStatus && <ImportSkill />}
          </div>
          {(setupCount > 0 || updateCount > 0 || fitCount > 0 || isStatus) && (
            <div role="group" aria-label={t("Status")} className="flex flex-wrap items-center gap-1.5">
              <SlidersHorizontal className="mx-1 text-mute" size={14} aria-hidden />
              {(setupCount > 0 || state === "setup") &&
                bar(t("Needs setup"), setupCount, state === "setup", () =>
                  filterState(state === "setup" ? null : "setup"),
                )}
              {(updateCount > 0 || state === "updates") &&
                bar(t("Updates"), updateCount, state === "updates", () =>
                  filterState(state === "updates" ? null : "updates"),
                )}
              {(fitCount > 0 || state === "fit") &&
                bar(t("Fits your business"), fitCount, state === "fit", () =>
                  filterState(state === "fit" ? null : "fit"),
                )}
            </div>
          )}
        </div>
      )}
      {!entered && !isStatus && showSkills && <SkillSets items={items} />}
      {entered ? (
        <Gallery items={data.items.filter((x) => x.kind === "playbook" && searched(x))} compact={installed} />
      ) : (
        <>
          {updates.length > 0 && <Rows title={t("Updates")} items={updates} />}
          {setup.length > 0 && <Rows title={t("Needs setup")} items={setup} />}
          {apps.show && (appQuery || kind) && (
            <AppChoices list={apps.list} query={appQuery} services={apps.services} />
          )}
          {showLocal && <FileSkills items={localItems} />}
          {showSkills && local.error && <ErrorNote error={local.error} />}
          {!showLocal && !local.loading && !local.error && items.length === 0 && !hasApps && (
            <Empty
              title={
                !filtered && installed
                  ? t("Nothing is installed from the marketplace yet.")
                  : t("Nothing matches that.")
              }
              action={
                current && query?.trim() ? (
                  <Button onClick={() => go("/market?" + new URLSearchParams({ q: query }))}>
                    {t("Search all marketplace items")}
                  </Button>
                ) : (
                  <Button
                    onClick={filtered ? clear : () => go(installed ? "/market" : "/market?view=sources")}
                  >
                    {filtered ? t("Clear filters") : installed ? t("Browse marketplace") : t("Sources")}
                  </Button>
                )
              }
            />
          )}
          {order.map((k) => {
            const group = items.filter((x) => !shown.has(x) && x.kind === k);
            return group.length ? (
              <Rows
                key={k}
                title={kindPlural(k)}
                items={group}
                showAll={!filtered && !installed && group.length > 6 ? () => filterBy(k) : undefined}
              />
            ) : null;
          })}
        </>
      )}
      {!entered && (
        <div className="mt-6 flex flex-wrap items-center gap-3 border-t border-line pt-4">
          <BookOpen size={20} aria-hidden className="text-fg2" />
          <span className="min-w-40 flex-1 text-fg2">{t("Building a service to sell?")}</span>
          <Button icon={ArrowUpRight} onClick={() => go("/playbooks")}>
            {t("Explore playbooks")}
          </Button>
        </div>
      )}
    </>
  );
}
