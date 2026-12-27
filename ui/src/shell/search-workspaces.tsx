import { useLayoutEffect, useRef, useState } from "react";
import type { MessageHit, Workspace } from "@/contracts";
import { useCurrentServer, useEngine, useOp, useOperations, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { locationName } from "@/features/agents/computer-keys";
import { openComputerMessage } from "@/features/agents/open-computer";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { useCan } from "./role";
import {
  type SearchHost,
  maySearchHost,
  messageSearchOps,
  searchTimeout,
  useSearchHosts,
} from "./search-hosts";

type Scope = Pick<SearchHost, "engine" | "server"> & { space: Workspace; key: string; name: string };
type Answer = { hits: MessageHit[] } | "searching" | "unavailable";
type Search = { query: string; controller: AbortController; answers: Map<string, Answer> };

const sameScope = (a: Scope | undefined, b: Scope) => a?.space === b.space && a.engine === b.engine;

export function useWorkspaceMessageSearch(query: string, enabled: boolean, close: () => void) {
  const [expanded, expand] = useState(false);
  const [selected, select] = useState(new Map<string, Scope>());
  const [batch, setBatch] = useState<Search>();
  const [opening, setOpening] = useState(false);
  const [failedOpen, setFailedOpen] = useState(false);
  const pending = useRef<AbortController>(null);
  const openingRef = useRef(false);
  const here = useWorkspace();
  const server = useCurrentServer();
  const engine = useEngine();
  const can = useCan();
  const { data: ops } = useOperations();
  const canSearch = messageSearchOps.every((op) => ops?.has(op) && can(op));
  const show = enabled && expanded;
  const remote = useSearchHosts(show, server);
  const spaces = useOp("workspaces.list", {});
  const active = spaces.error || !canSearch ? [] : (spaces.data ?? []);
  const hosts: SearchHost[] = [{ server, engine, phase: "ready", spaces: active }, ...remote];
  const scopes = (h: SearchHost): Scope[] =>
    h.phase === "ready"
      ? h.spaces.flatMap((space) =>
          space.state === "active" && (h.server.id !== server.id || space.id !== here.id)
            ? [
                {
                  server: h.server,
                  engine: h.engine,
                  space,
                  key: JSON.stringify([h.server.id, space.id]),
                  name: workspaceName(space, h.spaces),
                },
              ]
            : [],
        )
      : [];
  const chosen = hosts.flatMap(scopes).filter((s) => sameScope(selected.get(s.key), s));
  const answers =
    show && batch?.query === query && !batch.controller.signal.aborted ? batch.answers : undefined;

  useLayoutEffect(
    () => () => {
      pending.current?.abort();
      openingRef.current = false;
    },
    [query, show],
  );

  function reset() {
    pending.current?.abort();
    openingRef.current = false;
    setOpening(false);
    setFailedOpen(false);
    setBatch(undefined);
  }

  function toggle(scope: Scope) {
    reset();
    const next = new Map(selected);
    if (sameScope(next.get(scope.key), scope)) next.delete(scope.key);
    else next.set(scope.key, scope);
    select(next);
  }

  function search() {
    if (!show || query.length < 2 || !chosen.length) return;
    reset();
    const controller = (pending.current = new AbortController());
    setBatch({ query, controller, answers: new Map(chosen.map((s) => [s.key, "searching"])) });
    for (const scope of chosen) {
      const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(searchTimeout)]);
      const report = (answer: Answer) => {
        if (!controller.signal.aborted)
          setBatch((current) => {
            if (current?.controller !== controller) return current;
            return { ...current, answers: new Map(current.answers).set(scope.key, answer) };
          });
      };
      if (!maySearchHost(scope.engine, scope.server)) {
        report("unavailable");
        continue;
      }
      void scope.engine
        .call("messages.search", { query, limit: 6 }, { workspace: scope.space.id, signal })
        .then(
          (hits) => report({ hits }),
          () => report("unavailable"),
        );
    }
  }

  async function open(scope: Scope, hit: MessageHit) {
    const controller = pending.current;
    if (!answers || !controller || controller.signal.aborted || openingRef.current) return;
    if (!maySearchHost(scope.engine, scope.server)) {
      setFailedOpen(true);
      return;
    }
    openingRef.current = true;
    setOpening(true);
    setFailedOpen(false);
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(searchTimeout)]);
    try {
      const message = await scope.engine.call(
        "messages.get",
        { id: hit.message_id },
        { workspace: scope.space.id, signal },
      );
      if (controller.signal.aborted) return;
      if (
        !maySearchHost(scope.engine, scope.server) ||
        message.id !== hit.message_id ||
        message.conversation_id !== hit.conversation_id ||
        message.workspace_id !== scope.space.id ||
        !openComputerMessage(
          { server, workspace: here.id },
          scope.server,
          scope.space.id,
          hit.conversation_id,
          hit.message_id,
        )
      )
        throw Error();
      close();
    } catch {
      if (!controller.signal.aborted) setFailedOpen(true);
    } finally {
      if (!controller.signal.aborted) {
        openingRef.current = false;
        setOpening(false);
      }
    }
  }

  const results = chosen.flatMap((scope) => {
    const answer = answers?.get(scope.key);
    return typeof answer === "object"
      ? answer.hits.map((hit) => ({
          id: JSON.stringify([scope.key, hit.message_id]),
          title: hit.conversation_title || t("Conversation"),
          excerpt: hit.snippet.replaceAll(/[[\]]/g, ""),
          origin: scope.name + " · " + locationName(scope.server),
          open: () => void open(scope, hit),
        }))
      : [];
  });

  const controls = enabled && (
    <section
      role="group"
      aria-label={t("Other workspaces")}
      className="border-b border-line px-4 py-2 text-sm"
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key.startsWith("Arrow")) e.stopPropagation();
      }}
    >
      <Button
        size="sm"
        kind="ghost"
        aria-expanded={show}
        aria-controls="search-workspaces"
        onClick={() => {
          reset();
          select(new Map());
          expand(!expanded);
        }}
      >
        {t("Search messages in other workspaces")}
      </Button>
      {show && (
        <div id="search-workspaces" className="space-y-2 pb-1">
          <div className="max-h-[min(10rem,25vh)] space-y-2 overflow-y-auto">
            {hosts.map((host) => {
              const options = scopes(host);
              if (host.engine === engine && !options.length && remote.length > 0) return null;
              const name = locationName(host.server);
              return (
                <fieldset key={host.server.id}>
                  <legend className="font-medium">{name}</legend>
                  {host.phase === "loading" && <p role="status">{t("Loading workspaces")}</p>}
                  {host.phase === "unavailable" && <p role="status">{t("Workspaces unavailable")}</p>}
                  {host.phase === "ready" && !options.length && <p>{t("No other workspaces to search")}</p>}
                  {options.map((scope) => {
                    const checked = sameScope(selected.get(scope.key), scope);
                    const answer = checked ? answers?.get(scope.key) : undefined;
                    return (
                      <div key={scope.key} className="flex flex-wrap items-center gap-x-2">
                        <label className="flex items-center gap-2 py-0.5">
                          <input type="checkbox" checked={checked} onChange={() => toggle(scope)} />
                          <bdi>{scope.name}</bdi>
                        </label>
                        {answer && (typeof answer !== "object" || !answer.hits.length) && (
                          <span role="status" className="text-xs text-mute">
                            {answer === "searching"
                              ? t("Searching messages")
                              : answer === "unavailable"
                                ? t("Message search unavailable")
                                : t("No matching messages")}
                          </span>
                        )}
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
              {t("Opening message")}
            </span>
          )}
          {failedOpen && answers && (
            <p role="alert">{t("This message is unavailable. Search again to refresh the results.")}</p>
          )}
        </div>
      )}
    </section>
  );
  return { controls, results };
}
