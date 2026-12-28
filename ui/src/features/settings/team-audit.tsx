import { useLayoutEffect, useRef, useState } from "react";
import type { TeamAuditScope } from "@/contracts";
import { asError, type EngineError, useCall, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Section, Waiting } from "@/kit";

export function TeamAudit() {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const scope = useOp("audit.team_scope", {}, { topics: ["devices", "workspaces", "holds"] });
  return (
    <Section title={t("Team audit log")}>
      {scope.error ? (
        <ErrorNote error={scope.error} onRetry={() => void scope.refetch()} />
      ) : scope.data === undefined ? (
        <Waiting />
      ) : scope.data === null ? (
        <p className="text-sm text-fg2">
          {t(
            "Open an active workspace in a saved team. Members need a confirmed device with access to their personal and shared workspaces.",
          )}
        </p>
      ) : (
        <Download key={JSON.stringify([server.id, workspace.id, scope.data.own_only])} scope={scope.data} />
      )}
    </Section>
  );
}

function Download({ scope }: { scope: TeamAuditScope }) {
  const call = useCall();
  const pending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [page, setPage] = useState<{ count: number; before?: number }>();
  useLayoutEffect(() => () => pending.current?.abort(), [call]);

  async function download(before?: number) {
    if (pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    setError(undefined);
    try {
      // No query or mutation cache should retain the contents of the download.
      const result = await call("audit.team_export", before === undefined ? {} : { before }, request.signal);
      if (request.signal.aborted) return;
      if (result.count > 0) {
        const url = URL.createObjectURL(
          new Blob([result.jsonl], { type: "application/x-ndjson;charset=utf-8" }),
        );
        try {
          const link = document.createElement("a");
          link.href = url;
          link.download =
            "chausar-team-audit-" +
            new Date().toISOString().slice(0, 10) +
            (before === undefined ? "" : "-before-" + before) +
            ".jsonl";
          link.click();
        } finally {
          setTimeout(() => URL.revokeObjectURL(url), 10000);
        }
      }
      setPage({ count: result.count, before: result.next_before ?? undefined });
    } catch (err) {
      if (!request.signal.aborted) setError(asError(err));
    } finally {
      pending.current = null;
      if (!request.signal.aborted) setBusy(false);
    }
  }

  return (
    <div className="space-y-3 text-sm">
      <p>
        {scope.own_only
          ? t("Only your actions on this device in your personal and shared team workspaces are included.")
          : t("Includes actions by everyone in the team’s active shared and personal workspaces.")}
      </p>
      <p className="text-fg2">
        {t(
          "Each JSON Lines file lists up to {limit} recent events, newest first. It omits names, message text and credentials. Each export is recorded.",
          { limit: scope.limit },
        )}
      </p>
      <div className="flex flex-wrap gap-2">
        <Button kind="primary" busy={busy} onClick={() => void download()}>
          {t("Download audit log")}
        </Button>
        {page?.before !== undefined && (
          <Button disabled={busy} onClick={() => void download(page.before)}>
            {t("Download older events")}
          </Button>
        )}
      </div>
      {error ? (
        <ErrorNote error={error} />
      ) : !busy && page ? (
        <p role="status">
          {page.count === 0
            ? t("No events were available for this download.")
            : tn(page.count, "This file contains one event.", "This file contains {n} events.")}
        </p>
      ) : null}
    </div>
  );
}
