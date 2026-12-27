import { useLayoutEffect, useRef, useState } from "react";
import type { Workspace } from "@/contracts";
import { useCurrentServer, useEngine, useOp, useOperations, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { locationName } from "@/features/agents/computer-keys";
import { openWorkspaceResult } from "@/features/agents/open-computer";
import { t, tn } from "@/i18n";
import { Button } from "@/kit/button";
import { usePlace } from "./router";
import { type SearchHost, maySearchHost, searchTimeout, useSearchHosts } from "./search-hosts";
import {
  type WorkspaceHit,
  resolveWorkspaceHit,
  resources,
  searchResource,
  workspaceAccess,
  workspaceCall,
} from "./search-resources";

type Scope = Pick<SearchHost, "engine" | "server" | "ops"> & { space: Workspace; key: string; name: string };
type Answer = { hits: WorkspaceHit[]; incomplete: boolean } | "searching" | "unavailable";
type Search = {
  query: string;
  place: ReturnType<typeof usePlace>;
  controller: AbortController;
  reads: Map<string, AbortController>;
  answers: Map<string, Answer>;
};

export function useWorkspaceSearch(
  query: string,
  enabled: boolean,
  close: () => void,
  focusResults: () => void,
) {
  const [expanded, expand] = useState(false);
  const [selected, select] = useState(new Map<string, Scope["engine"]>());
  const [batch, setBatch] = useState<Search>();
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState<"unavailable" | "draft">();
  const pending = useRef<AbortController>(null);
  const openingRef = useRef<WorkspaceHit>(null);
  const here = useWorkspace();
  const server = useCurrentServer();
  const engine = useEngine();
  const place = usePlace();
  const { data: ops } = useOperations();
  const show = enabled && expanded;
  const remote = useSearchHosts(show, server);
  const spaces = useOp("workspaces.list", {}, { enabled: show, topics: ["devices"] });
  const active = spaces.error ? [] : (spaces.data ?? []);
  const hosts: SearchHost[] = [
    {
      server,
      engine,
      phase: spaces.error ? "unavailable" : spaces.data ? "ready" : "loading",
      spaces: active,
      ops: new Set(ops?.keys()),
    },
    ...remote,
  ];
  const scopes = (h: SearchHost): Scope[] =>
    h.phase === "ready"
      ? h.spaces.flatMap((space) =>
          space.state === "active" && (h.server.id !== server.id || space.id !== here.id)
            ? [
                {
                  server: h.server,
                  engine: h.engine,
                  ops: h.ops,
                  space,
                  key: JSON.stringify([h.server.id, space.id]),
                  name: workspaceName(space, h.spaces),
                },
              ]
            : [],
        )
      : [];
  const chosen = hosts
    .flatMap(scopes)
    .filter((s) => selected.get(s.key) === s.engine && maySearchHost(s.engine, s.server));
  const current =
    show && batch?.query === query && batch.place === place && !batch.controller.signal.aborted
      ? batch
      : undefined;
  const answers = current?.answers;

  useLayoutEffect(
    () => () => {
      pending.current?.abort();
      openingRef.current = null;
    },
    [query, show, place],
  );

  function reset() {
    pending.current?.abort();
    openingRef.current = null;
    setOpening(false);
    setOpenError(undefined);
    setBatch(undefined);
  }

  function toggle(scope: Scope) {
    reset();
    const next = new Map(selected);
    if (next.get(scope.key) === scope.engine) next.delete(scope.key);
    else next.set(scope.key, scope.engine);
    select(next);
  }

  function search() {
    if (!show || query.length < 2 || !chosen.length) return;
    reset();
    const controller = (pending.current = new AbortController());
    const reads = new Map(chosen.map((s) => [s.key, new AbortController()]));
    setBatch({ query, place, controller, reads, answers: new Map(chosen.map((s) => [s.key, "searching"])) });
    for (const scope of chosen) {
      const read = reads.get(scope.key)!;
      const lifetime = AbortSignal.any([controller.signal, read.signal]);
      const report = (answer: Answer) => {
        if (!controller.signal.aborted)
          setBatch((previous) => {
            if (previous?.controller !== controller) return previous;
            return { ...previous, answers: new Map(previous.answers).set(scope.key, answer) };
          });
      };
      const invalidate = () => {
        read.abort();
        report("unavailable");
      };
      const offStatus = scope.engine.onStatus(() => {
        if (scope.engine.status.state !== "online") invalidate();
      });
      const offReset = scope.engine.onReset(invalidate);
      const offEvent = scope.engine.onEvent((event) => {
        if (event.topic === "devices" || (event.topic === "workspaces" && event.entity_id === scope.space.id))
          invalidate();
      });
      lifetime.addEventListener(
        "abort",
        () => {
          offStatus();
          offReset();
          offEvent();
        },
        { once: true },
      );
      void searchScope(scope, query, lifetime).then((answer) => {
        if (!lifetime.aborted && maySearchHost(scope.engine, scope.server)) report(answer);
      });
    }
    focusResults();
  }

  async function open(scope: Scope, hit: WorkspaceHit) {
    const answer = answers?.get(scope.key);
    const read = current?.reads.get(scope.key);
    if (
      !current ||
      !read ||
      read.signal.aborted ||
      openingRef.current ||
      typeof answer !== "object" ||
      !answer.hits.includes(hit) ||
      !maySearchHost(scope.engine, scope.server)
    )
      return;
    openingRef.current = hit;
    setOpening(true);
    setOpenError(undefined);
    const address = location.href;
    const lifetime = AbortSignal.any([current.controller.signal, read.signal]);
    const signal = AbortSignal.any([lifetime, AbortSignal.timeout(searchTimeout)]);
    try {
      const call = workspaceCall(scope.engine, scope.space.id, signal);
      const to = await resolveWorkspaceHit(call, hit, scope.space.id, scope.ops);
      if (lifetime.aborted || location.href !== address) return;
      if (document.querySelector("[data-chat-recording],[data-draft-busy]")) {
        setOpenError("draft");
        return;
      }
      if (
        signal.aborted ||
        !to ||
        !maySearchHost(scope.engine, scope.server) ||
        !openWorkspaceResult({ server, workspace: here.id }, scope.server, scope.space.id, to)
      )
        throw Error();
      close();
    } catch {
      if (!lifetime.aborted) {
        setOpenError("unavailable");
        setBatch((previous) => {
          if (previous?.controller !== current.controller || previous.answers.get(scope.key) !== answer)
            return previous;
          const fresh = { ...answer, hits: answer.hits.filter((h) => h !== hit) };
          return { ...previous, answers: new Map(previous.answers).set(scope.key, fresh) };
        });
      }
    } finally {
      if (openingRef.current === hit) {
        openingRef.current = null;
        setOpening(false);
      }
    }
  }

  const results = chosen.flatMap((scope) => {
    const answer = answers?.get(scope.key);
    return typeof answer === "object"
      ? answer.hits.map((hit) => ({
          ...hit,
          id: JSON.stringify([scope.key, hit.resource.op, hit.resource.title, hit.id]),
          origin: scope.name + " · " + locationName(scope.server),
          open: () => void open(scope, hit),
        }))
      : [];
  });

  const controls = enabled && (
    <section
      aria-label={t("Other workspaces")}
      className="shrink-0 border-b border-line px-4 py-2 text-sm"
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key.startsWith("Arrow")) e.stopPropagation();
      }}
    >
      <Button
        size="sm"
        kind="ghost"
        aria-expanded={show}
        aria-controls={show ? "search-workspaces" : undefined}
        onClick={() => {
          reset();
          select(new Map());
          expand(!expanded);
        }}
      >
        {t("Search other workspaces")}
      </Button>
      {show && (
        <div id="search-workspaces" className="space-y-2 pb-1">
          <div className="max-h-[min(10rem,25vh)] space-y-2 overflow-y-auto">
            {hosts.map((host) => {
              const options = scopes(host);
              if (host.engine === engine && host.phase === "ready" && !options.length && remote.length > 0)
                return null;
              return (
                <fieldset key={host.server.id}>
                  <legend className="font-medium">{locationName(host.server)}</legend>
                  {host.phase === "loading" && <p role="status">{t("Loading workspaces")}</p>}
                  {host.phase === "unavailable" && <p role="status">{t("Workspaces unavailable")}</p>}
                  {host.phase === "ready" && !options.length && <p>{t("No other workspaces to search")}</p>}
                  {options.map((scope) => {
                    const checked = selected.get(scope.key) === scope.engine;
                    const answer = checked ? answers?.get(scope.key) : undefined;
                    return (
                      <div key={scope.key} className="flex flex-wrap items-center gap-x-2">
                        <label className="flex items-center gap-2 py-0.5">
                          <input type="checkbox" checked={checked} onChange={() => toggle(scope)} />
                          <bdi>{scope.name}</bdi>
                        </label>
                        <span role="status" className="text-xs text-mute">
                          {answer &&
                            t("{workspace}: {status}", {
                              workspace: scope.name,
                              status: resultStatus(answer),
                            })}
                        </span>
                      </div>
                    );
                  })}
                </fieldset>
              );
            })}
          </div>
          <Button size="sm" disabled={query.length < 2 || !chosen.length} onClick={search}>
            {t("Search selected workspaces")}
          </Button>
          {opening && answers && (
            <span role="status" className="ml-2">
              {t("Opening result")}
            </span>
          )}
          {openError && answers && (
            <p role="alert">
              {openError === "draft"
                ? t("Finish recording or sending your draft before opening another workspace.")
                : t("This result is unavailable. Search again to refresh the results.")}
            </p>
          )}
        </div>
      )}
    </section>
  );
  return { controls, results };
}

async function searchScope(scope: Scope, query: string, lifetime: AbortSignal): Promise<Answer> {
  const signal = AbortSignal.any([lifetime, AbortSignal.timeout(searchTimeout)]);
  const call = workspaceCall(scope.engine, scope.space.id, signal);
  try {
    const me = await workspaceAccess(call, scope.space.id);
    if (!me) return "unavailable";
    const available = resources(scope.ops, me);
    const found = await Promise.allSettled(available.map((f) => searchResource(call, f, query)));
    if (!found.some((result) => result.status === "fulfilled")) return "unavailable";
    return {
      hits: found.flatMap((r) => (r.status === "fulfilled" ? r.value : [])),
      incomplete: found.some((r) => r.status === "rejected"),
    };
  } catch {
    return "unavailable";
  }
}

function resultStatus(answer: Answer) {
  if (answer === "searching") return t("Searching");
  if (answer === "unavailable") return t("Search unavailable");
  if (answer.incomplete) return t("Some resources could not be searched");
  return answer.hits.length ? tn(answer.hits.length, "1 match", "{n} matches") : t("No matches");
}
