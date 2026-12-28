import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { opQuery, useEngine, useHas, useWorkspace, type EngineError } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import type { Detail } from "./words";

export function ReviewLinkedPlugin({ id, children }: { id: string; children: (d: Detail) => ReactNode }) {
  const owner = useOwner();
  const supported = useHas("market.get");
  const valid = /^[a-z0-9][a-z0-9-]{0,63}$/.test(id);
  const page = useQuery<Detail, EngineError>({
    ...opQuery(useEngine(), useWorkspace().id, "market.get", { kind: "mcp", id, source: "chausar" }),
    enabled: valid && owner === true && supported,
    refetchOnMount: "always",
  });
  const unavailable = (
    <p role="status">
      {t("This exact package is unavailable. Check the marketplace for a current version.")}
    </p>
  );
  if (!valid || owner === false) return unavailable;
  if (owner === undefined) return <Waiting />;
  if (!supported || page.error?.code === "not_found") return unavailable;
  if (page.error) return <ErrorNote error={page.error} onRetry={() => void page.refetch()} />;
  const d = page.data;
  if (!page.isFetchedAfterMount || !d) return <Waiting />;
  return d.kind === "mcp" && d.id === id && d.source.id === "chausar" && d.identity.kind === "built_in"
    ? children(d)
    : unavailable;
}
