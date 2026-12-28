import { useEffect, useRef, useState } from "react";
import type { Approval, ExecutorDescription } from "@/contracts";
import { useCall, useEvents, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";

// The service can describe only the paths the engine bound to this decision.
// Keep the request and the usual one-time answer controls separate from its reply.
export function executorPaths({ tool, effect, facts }: Pick<Approval, "tool" | "effect" | "facts">) {
  const lines = facts.shown ?? [];
  const action = lines[1];
  if (
    !tool.startsWith("mcp.") ||
    effect !== "admin" ||
    facts.connector !== "mcp" ||
    !facts.object_id ||
    !facts.bound ||
    lines[0]?.label !== "Server" ||
    lines[0].written ||
    action?.label !== "MCP action" ||
    action.written ||
    !action.digest ||
    action.text !== "call"
  )
    return;
  const paths = lines.filter((line) => !line.written && line.label === "Batch action");
  if (paths.length && paths.length <= 100) return paths;
}

export function ExecutorReview({ approval }: { approval: Approval }) {
  const workspace = useWorkspace().id;
  const online = useStatus().state === "online";
  const available = useHas("mcp.executor_describe");
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const paths = executorPaths(approval);
  const seen = approval.facts.bound;
  if (
    !available ||
    !online ||
    !seen ||
    !paths ||
    me.error ||
    !me.data?.host_owner ||
    approval.state !== "pending" ||
    approval.workspace_id !== workspace
  )
    return null;
  if (paths.some((line) => !line.digest))
    return (
      <p className="mb-2 text-sm text-fg2">
        {t("To look up actions, check that describe is available and set to read or fetch in Connections.")}
      </p>
    );
  return (
    <Lookup
      key={JSON.stringify([workspace, approval.id, seen])}
      id={approval.id}
      seen={seen}
      paths={paths.map((line) => line.text)}
    />
  );
}

function Lookup({ id, seen, paths }: { id: string; seen: string; paths: string[] }) {
  const call = useCall();
  const pending = useRef<AbortController | null>(null);
  const [result, setResult] = useState<ExecutorDescription[] | "busy" | "failed">();
  useEffect(() => () => pending.current?.abort(), []);
  useEvents((event) => {
    if (
      (event.topic === "mcp_servers" &&
        (!pending.current ||
          event.kind !== "state" ||
          (event.data as { to?: string } | null)?.to !== "ready")) ||
      (event.topic === "approvals" && event.entity_id === id && event.kind !== "watching")
    ) {
      pending.current?.abort();
      pending.current = null;
      setResult(undefined);
    }
  });

  async function lookup() {
    if (pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setResult("busy");
    try {
      const items = await call("mcp.executor_describe", { id, seen }, request.signal);
      if (request.signal.aborted) return;
      setResult(
        items.length === paths.length && items.every((item, i) => item.path === paths[i]) ? items : "failed",
      );
    } catch {
      if (!request.signal.aborted) setResult("failed");
    } finally {
      if (pending.current === request) pending.current = null;
    }
  }

  return (
    <section className="mb-3 space-y-2 text-sm" aria-label={t("Executor actions")}>
      <p className="text-fg2">
        {t("Look up only the action paths with Executor. This leaves the request waiting for your decision.")}
      </p>
      <Button size="sm" busy={result === "busy"} onClick={() => void lookup()}>
        {t("Look up Executor actions")}
      </Button>
      <div role="status">
        {result === "failed" &&
          t("Could not check every path. Check the connection and review the original request.")}
        {Array.isArray(result) && (
          <>
            <p className="text-mute">
              {t("Descriptions from Executor may be inaccurate. Check the original details below.")}
            </p>
            <ol className="list-decimal space-y-1 pl-5 wrap-anywhere">
              {result.map(({ path, description }, index) => (
                <li key={index}>
                  <code dir="ltr">{path}</code>
                  <p dir="auto">{description ?? t("Path listed without a description.")}</p>
                </li>
              ))}
            </ol>
          </>
        )}
      </div>
    </section>
  );
}
