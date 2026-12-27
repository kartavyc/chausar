import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { Query, QueryResult } from "@/contracts";
import { type EngineError, opQuery, useEngine, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, count, ErrorNote, List, Row, StateLabel, toast, Waiting } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { WORDS as PEOPLE } from "../customers/words";
import { WORDS as MONEY } from "../money/words";
import { placeOf } from "../records/kinds";
import { RecordLinks } from "./record-links";

const words = { ...MONEY, ...PEOPLE };
const linkReads = ["objects.get", "objects.type_get", "objects.whose"] as const;

export function SourceRecords({ query, figure, back }: { query: Query; figure?: string; back?: () => void }) {
  const [offset, setOffset] = useState(0);
  const [record, setRecord] = useState<string>();
  const limit = 50;
  const workspace = useWorkspace().id;
  const cache = useQueryClient();
  // These are full source records, unlike the projected live table. Release
  // them when the sheet closes and ask again under the next reader's access.
  const options = opQuery(useEngine(), workspace, "objects.query", { ...query, offset, limit }, [
    "objects",
    "object_types",
    "permissions",
  ]);
  const rows = useQuery<QueryResult, EngineError>({
    ...options,
    queryKey: [...options.queryKey, "dashboard"],
    gcTime: 0,
    refetchOnMount: "always",
    refetchInterval: 60_000,
  });
  const can = useCan();
  const hasLinkReads = useHasAll(linkReads);
  const canInspect = hasLinkReads && linkReads.every(can);
  const total = rows.data?.total ?? 0;
  const saved = () => {
    setRecord(undefined);
    setOffset(0);
    void cache.invalidateQueries({ queryKey: ["dashboards.data", workspace] });
    void rows.refetch();
    toast(t("Link correction saved"));
  };
  if (record && canInspect)
    return <RecordLinks id={record} back={() => setRecord(undefined)} onSaved={saved} />;
  return (
    <>
      {back && (
        <button type="button" className="mb-2 text-sm text-link" onClick={back}>
          {t("Back to all")}
        </button>
      )}
      {rows.error ? (
        <ErrorNote error={rows.error} onRetry={() => void rows.refetch()} />
      ) : rows.data ? (
        <>
          {figure !== undefined && (
            <p className="mb-2 text-sm font-medium">{t("Current figure: {value}", { value: figure })}</p>
          )}
          <div className="flex flex-wrap items-center gap-2 text-sm text-fg2">
            <span className="mr-auto">{t("Matching records: {n}", { n: count(total) })}</span>
            {offset > 0 && (
              <Button size="sm" onClick={() => setOffset(offset - limit)}>
                {t("Previous")}
              </Button>
            )}
            {offset + limit < total && (
              <Button size="sm" onClick={() => setOffset(offset + limit)}>
                {t("Next")}
              </Button>
            )}
          </div>
          <List>
            {(rows.data.rows ?? []).map((r) => {
              const name = r.title || t("Untitled");
              return (
                <Row
                  key={r.id}
                  title={name}
                  meta={r.state && <StateLabel state={r.state} words={words} />}
                  onOpen={
                    can("objects.get") && canOpen(placeOf(r)) ? () => openPanel(placeOf(r), r.id) : undefined
                  }
                  actions={
                    canInspect && (
                      <Button
                        size="sm"
                        kind="ghost"
                        aria-label={t("Review links for {name}", { name })}
                        onClick={() => setRecord(r.id)}
                      >
                        {t("Review links")}
                      </Button>
                    )
                  }
                  showActions
                />
              );
            })}
          </List>
        </>
      ) : (
        <Waiting rows={3} />
      )}
    </>
  );
}
